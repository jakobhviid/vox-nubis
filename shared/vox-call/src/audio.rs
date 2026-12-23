//! The audio pipeline (ARCHITECTURE.md, "Calls", "Audio"): what the microphone gives, cleaned and encoded for the
//! call; and what arrives, decoded for the speakers.
//!
//! Everything runs at 48 kHz, mono, in 10 ms frames of 480 samples (`f32`, -1.0 to 1.0): Opus's native rate, and the
//! frame size of both noise suppressors. Opus packets carry 20 ms, two frames.
//!
//! **Capture:** echo cancellation (AEC3 from Google's audio processing module with the `apm` feature, or the
//! platform's own), then noise suppression (RNNoise in pure Rust, `nnnoiseless`), then the encoder. The level of what
//! is sent says when the person is speaking ([`SpeakingDetector`]). The chain, and why, is measured
//! (`tests/audio_measure`; ARCHITECTURE.md, "Audio"). With [`CapturePipeline::record_to`] the far end, the
//! microphone and what is sent are written to WAV files, to analyse a real room.
//!
//! **Playback:** each remote participant's Opus packets decoded on their own, a lost packet concealed by the
//! decoder; the decoded frames go to the canceller as the far end, then to the speakers.

use std::collections::VecDeque;

pub const SAMPLE_RATE: u32 = 48_000;
/// One frame: 10 ms at 48 kHz.
pub const FRAME: usize = 480;
/// One Opus packet: 20 ms.
pub const PACKET_FRAMES: usize = 2;
pub const PACKET_SAMPLES: usize = FRAME * PACKET_FRAMES;
pub const PACKET_DURATION: std::time::Duration = std::time::Duration::from_millis(20);

#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("the Opus codec failed: {0}")]
    Opus(#[from] opus::Error),
    #[error("the audio processing module failed: {0}")]
    Processing(String),
}

/// The loudness of samples, in dBFS: 0 for full scale, about -96 for silence.
pub fn level_dbfs(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return -96.0;
    }
    let mean_square = samples.iter().map(|sample| sample * sample).sum::<f32>() / samples.len() as f32;
    (10.0 * mean_square.max(1e-10).log10()).max(-96.0)
}

/// Cleans the microphone's frames: echo cancellation, noise suppression, gain. One instance per microphone.
pub trait CaptureProcessor: Send {
    /// Processes one 10 ms frame in place.
    fn process_capture(&mut self, frame: &mut [f32]);
    /// The far end: a frame that went to the speakers, for echo cancellation.
    fn process_render(&mut self, _frame: &[f32]) {}
    fn name(&self) -> &'static str;
    /// What runs, in order, for the log: its name, or a chain's names (`webrtc-apm then rnnoise`).
    fn describe(&self) -> String {
        self.name().to_string()
    }
    /// Whether it cancels echo.
    fn cancels_echo(&self) -> bool {
        false
    }
    /// The echo canceller's own view of the echo, where it has one.
    fn echo_report(&self) -> Option<EchoReport> {
        None
    }
}

/// What an echo canceller says of the echo it is cancelling (AEC3's statistics), for the log.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EchoReport {
    /// The delay it found from a frame handed to the speakers to its echo at the microphone.
    pub delay_ms: Option<u32>,
    /// Echo return loss: how much quieter the echo is at the microphone than the far end, in dB.
    pub echo_return_loss: Option<f64>,
    /// Echo return loss enhancement: how much the canceller took off the echo, in dB.
    pub erle: Option<f64>,
}

/// Processors run one after another, each given the far end.
pub struct Chain(pub Vec<Box<dyn CaptureProcessor>>);

impl CaptureProcessor for Chain {
    fn process_capture(&mut self, frame: &mut [f32]) {
        self.0.iter_mut().for_each(|processor| processor.process_capture(frame));
    }

    fn process_render(&mut self, frame: &[f32]) {
        self.0.iter_mut().for_each(|processor| processor.process_render(frame));
    }

    fn name(&self) -> &'static str {
        "chain"
    }

    fn describe(&self) -> String {
        self.0.iter().map(|processor| processor.describe()).collect::<Vec<_>>().join(" then ")
    }

    fn cancels_echo(&self) -> bool {
        self.0.iter().any(|processor| processor.cancels_echo())
    }

    fn echo_report(&self) -> Option<EchoReport> {
        self.0.iter().find_map(|processor| processor.echo_report())
    }
}

/// No processing: the platform cleans the microphone itself (macOS's voice processing, PipeWire's echo-cancel).
pub struct Passthrough;

impl CaptureProcessor for Passthrough {
    fn process_capture(&mut self, _frame: &mut [f32]) {}

    fn name(&self) -> &'static str {
        "none"
    }
}

/// Noise suppression with RNNoise (`nnnoiseless`, pure Rust).
pub struct RnNoise {
    state: Box<nnnoiseless::DenoiseState<'static>>,
    scaled: Vec<f32>,
    cleaned: Vec<f32>,
    /// RNNoise's first frame is a fade-in; it is skipped.
    primed: bool,
}

impl Default for RnNoise {
    fn default() -> Self {
        Self { state: nnnoiseless::DenoiseState::new(), scaled: vec![0.0; FRAME], cleaned: vec![0.0; FRAME], primed: false }
    }
}

impl CaptureProcessor for RnNoise {
    fn process_capture(&mut self, frame: &mut [f32]) {
        // RNNoise works on 16-bit sample values held in f32.
        for (scaled, sample) in self.scaled.iter_mut().zip(frame.iter()) {
            *scaled = sample * 32768.0;
        }
        // Its voice probability is not used: speaking is read from the level, whatever cleans the microphone.
        self.state.process_frame(&mut self.cleaned, &self.scaled);
        if self.primed {
            for (sample, cleaned) in frame.iter_mut().zip(self.cleaned.iter()) {
                *sample = (cleaned / 32768.0).clamp(-1.0, 1.0);
            }
        } else {
            self.primed = true;
        }
    }

    fn name(&self) -> &'static str {
        "rnnoise"
    }
}

/// How hard the module's noise suppression works: more takes more noise and more of the voice with it.
#[cfg(feature = "apm")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApmNoiseLevel {
    Low,
    Moderate,
    High,
    VeryHigh,
}

/// What the module runs. The high-pass filter always runs (echo cancellation needs it). The default is echo
/// cancellation alone: RNNoise suppresses noise better than the module does, and its gain controller raises what is
/// left of the echo (ARCHITECTURE.md, "Audio").
#[cfg(feature = "apm")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ApmSettings {
    /// AEC3, fed the far end through [`CaptureProcessor::process_render`].
    pub echo_cancellation: bool,
    pub noise_suppression: Option<ApmNoiseLevel>,
    /// The second gain controller's adaptive digital gain, towards a steady speech level. Off, only its limiter runs.
    pub gain_control: bool,
}

#[cfg(feature = "apm")]
impl Default for ApmSettings {
    fn default() -> Self {
        Self { echo_cancellation: true, noise_suppression: None, gain_control: false }
    }
}

/// Google's audio processing module: AEC3 echo cancellation, noise suppression and the second gain controller
/// (feature `apm`).
#[cfg(feature = "apm")]
pub struct WebRtcProcessing {
    processor: webrtc_audio_processing::Processor,
    echo_cancellation: bool,
}

#[cfg(feature = "apm")]
impl WebRtcProcessing {
    pub fn new() -> Result<Self, AudioError> {
        Self::with_settings(ApmSettings::default())
    }

    pub fn with_settings(settings: ApmSettings) -> Result<Self, AudioError> {
        let processor = webrtc_audio_processing::Processor::new(SAMPLE_RATE).map_err(|error| AudioError::Processing(format!("{error:?}")))?;
        Ok(Self::configured(processor, settings))
    }

    #[cfg(feature = "aec3-config")]
    pub fn with_aec3_config(settings: ApmSettings, mut aec3: EchoCanceller3Config) -> Result<Self, AudioError> {
        if !aec3.validate() {
            return Err(AudioError::Processing("AEC3's configuration is out of range".into()));
        }
        let processor = webrtc_audio_processing::Processor::with_aec3_config(SAMPLE_RATE, aec3).map_err(|error| AudioError::Processing(format!("{error:?}")))?;
        Ok(Self::configured(processor, settings))
    }

    fn configured(processor: webrtc_audio_processing::Processor, settings: ApmSettings) -> Self {
        use webrtc_audio_processing::config::{AdaptiveDigital, Config, EchoCanceller, GainController, GainController2, HighPassFilter, NoiseSuppression, NoiseSuppressionLevel};
        let level = |level: ApmNoiseLevel| match level {
            ApmNoiseLevel::Low => NoiseSuppressionLevel::Low,
            ApmNoiseLevel::Moderate => NoiseSuppressionLevel::Moderate,
            ApmNoiseLevel::High => NoiseSuppressionLevel::High,
            ApmNoiseLevel::VeryHigh => NoiseSuppressionLevel::VeryHigh,
        };
        processor.set_config(Config {
            echo_canceller: settings.echo_cancellation.then(EchoCanceller::default),
            noise_suppression: settings.noise_suppression.map(|chosen| NoiseSuppression { level: level(chosen), ..Default::default() }),
            high_pass_filter: Some(HighPassFilter::default()),
            gain_controller: Some(GainController::GainController2(GainController2 {
                adaptive_digital: settings.gain_control.then(AdaptiveDigital::default),
                ..Default::default()
            })),
            ..Default::default()
        });
        Self { processor, echo_cancellation: settings.echo_cancellation }
    }
}

#[cfg(feature = "aec3-config")]
pub use webrtc_audio_processing::experimental::EchoCanceller3Config;

#[cfg(feature = "apm")]
impl CaptureProcessor for WebRtcProcessing {
    fn process_capture(&mut self, frame: &mut [f32]) {
        let _ = self.processor.process_capture_frame([&mut frame[..]]);
    }

    fn process_render(&mut self, frame: &[f32]) {
        let _ = self.processor.analyze_render_frame([frame]);
    }

    fn name(&self) -> &'static str {
        "webrtc-apm"
    }

    fn cancels_echo(&self) -> bool {
        self.echo_cancellation
    }

    fn echo_report(&self) -> Option<EchoReport> {
        if !self.echo_cancellation {
            return None;
        }
        let stats = self.processor.get_stats();
        Some(EchoReport { delay_ms: stats.delay_ms, echo_return_loss: stats.echo_return_loss, erle: stats.echo_return_loss_enhancement })
    }
}

/// Whether Google's audio processing module is built in (the `apm` feature). The Linux app always builds it.
pub const APM_BUILT_IN: bool = cfg!(feature = "apm");

/// Who takes the speakers' echo out of the microphone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EchoCancellation {
    /// AEC3, from Google's audio processing module (feature `apm`), fed every frame the speakers play.
    Aec3,
    /// The platform, below the app: macOS's voice processing, or PipeWire's echo-cancel where the microphone is its
    /// source. A second canceller after one would only take more of the voice.
    Platform,
    /// None: the person turned it off (Preferences' Echo Cancellation), for a speakerphone that cancels its own echo,
    /// a studio, or a room where it misbehaves.
    Off,
}

/// How the microphone is cleaned before it is sent (ARCHITECTURE.md, "Audio"): echo cancellation, then RNNoise, each
/// on by default and each the person can turn off (Preferences' Echo Cancellation and Noise Suppression).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Processing {
    pub echo_cancellation: EchoCancellation,
    pub noise_suppression: bool,
}

impl Processing {
    /// What the platform does all of: macOS's voice processing cancels echo and suppresses noise below the app.
    pub const PLATFORM: Self = Self { echo_cancellation: EchoCancellation::Platform, noise_suppression: false };
}

/// AEC3, then RNNoise.
impl Default for Processing {
    fn default() -> Self {
        Self { echo_cancellation: EchoCancellation::Aec3, noise_suppression: true }
    }
}

/// The processors for the choice, in their order: echo cancellation first, on the microphone as it came (a canceller
/// models a linear echo path, which RNNoise's gains would break), then RNNoise. Where the module is not built in, or
/// fails to start, the chain has no echo canceller, which [`CaptureProcessor::cancels_echo`] tells.
pub fn processor_for(processing: Processing) -> Box<dyn CaptureProcessor> {
    let mut chain: Vec<Box<dyn CaptureProcessor>> = Vec::new();
    if processing.echo_cancellation == EchoCancellation::Aec3 {
        #[cfg(feature = "apm")]
        if let Ok(module) = WebRtcProcessing::new() {
            chain.push(Box::new(module));
        }
    }
    if processing.noise_suppression {
        chain.push(Box::new(RnNoise::default()));
    }
    match chain.len() {
        0 => Box::new(Passthrough),
        1 => chain.pop().expect("one processor"),
        _ => Box::new(Chain(chain)),
    }
}

/// A frame at least this loud (after noise suppression) counts towards speaking.
pub const SPEAKING_ON_DBFS: f32 = -45.0;
/// While speaking, a frame at least this loud keeps it on: between the two thresholds nothing changes.
pub const SPEAKING_OFF_DBFS: f32 = -55.0;
/// Loud frames in a row (10 ms each) before speaking starts: 100 ms, so a click does not count.
pub const SPEAKING_ON_FRAMES: u32 = 10;
/// Quiet frames in a row before speaking stops: a second, as Talk's web client waits.
pub const SPEAKING_OFF_FRAMES: u32 = 100;

/// Speaking, from the level of what is sent, with hysteresis: on after 100 ms at or above -45 dBFS, off after a
/// second below -55 dBFS. Others are told each change (the `status` data channel), and the window lights the tile.
#[derive(Debug, Default)]
pub struct SpeakingDetector {
    speaking: bool,
    loud_frames: u32,
    quiet_frames: u32,
}

impl SpeakingDetector {
    /// Feeds one frame's level; returns the new state when it changed.
    pub fn update(&mut self, level_dbfs: f32) -> Option<bool> {
        if self.speaking {
            if level_dbfs >= SPEAKING_OFF_DBFS {
                self.quiet_frames = 0;
            } else {
                self.quiet_frames += 1;
                if self.quiet_frames >= SPEAKING_OFF_FRAMES {
                    *self = Self::default();
                    return Some(false);
                }
            }
        } else if level_dbfs >= SPEAKING_ON_DBFS {
            self.loud_frames += 1;
            if self.loud_frames >= SPEAKING_ON_FRAMES {
                *self = Self { speaking: true, ..Self::default() };
                return Some(true);
            }
        } else {
            self.loud_frames = 0;
        }
        None
    }

    /// Stops at once (the microphone was muted); `Some(false)` when it was speaking.
    pub fn stop(&mut self) -> Option<bool> {
        let was = self.speaking;
        *self = Self::default();
        was.then_some(false)
    }

    pub fn is_speaking(&self) -> bool {
        self.speaking
    }
}

/// An encoded 20 ms packet, and what capture noticed.
#[derive(Debug)]
pub struct Encoded {
    pub packet: Vec<u8>,
    /// Changed speaking state, when it changed.
    pub speaking: Option<bool>,
    /// Speech heard while muted started or stopped (not sent: for "You are muted").
    pub muted_speech: Option<bool>,
}

/// The microphone's side: frames in, Opus packets out.
pub struct CapturePipeline {
    processor: Box<dyn CaptureProcessor>,
    encoder: opus::Encoder,
    pending: Vec<f32>,
    out: Vec<u8>,
    muted: bool,
    speaking: SpeakingDetector,
    /// Speech while muted, read the same way from what would be sent.
    muted_speech: SpeakingDetector,
    /// A speaking change in a packet's first frame, reported with the packet; and one of the speech while muted.
    unreported: Option<bool>,
    unreported_muted: Option<bool>,
    recording: Option<Recording>,
}

/// The three tracks of [`CapturePipeline::record_to`].
struct Recording {
    far: WavWriter,
    microphone: WavWriter,
    sent: WavWriter,
}

/// A mono 16-bit WAV file at 48 kHz, written as it goes; its sizes are filled in when it is dropped.
struct WavWriter {
    file: std::io::BufWriter<std::fs::File>,
    samples: u32,
}

impl WavWriter {
    fn create(path: &std::path::Path) -> std::io::Result<Self> {
        use std::io::Write;
        let mut file = std::io::BufWriter::new(std::fs::File::create(path)?);
        let mut header = Vec::with_capacity(44);
        header.extend_from_slice(b"RIFF\0\0\0\0WAVEfmt ");
        header.extend_from_slice(&16u32.to_le_bytes());
        header.extend_from_slice(&1u16.to_le_bytes());
        header.extend_from_slice(&1u16.to_le_bytes());
        header.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
        header.extend_from_slice(&(SAMPLE_RATE * 2).to_le_bytes());
        header.extend_from_slice(&2u16.to_le_bytes());
        header.extend_from_slice(&16u16.to_le_bytes());
        header.extend_from_slice(b"data\0\0\0\0");
        file.write_all(&header)?;
        Ok(Self { file, samples: 0 })
    }

    /// A write that fails (a full disk) loses the recording, never the call.
    fn write(&mut self, frame: &[f32]) {
        use std::io::Write;
        let bytes: Vec<u8> = frame.iter().flat_map(|sample| ((sample.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes()).collect();
        if self.file.write_all(&bytes).is_ok() {
            self.samples += frame.len() as u32;
        }
    }
}

impl Drop for WavWriter {
    fn drop(&mut self) {
        use std::io::{Seek, SeekFrom, Write};
        let data = self.samples * 2;
        let _ = self.file.seek(SeekFrom::Start(4)).and_then(|_| self.file.write_all(&(36 + data).to_le_bytes()));
        let _ = self.file.seek(SeekFrom::Start(40)).and_then(|_| self.file.write_all(&data.to_le_bytes()));
        let _ = self.file.flush();
    }
}

impl CapturePipeline {
    pub fn new(processor: Box<dyn CaptureProcessor>) -> Result<Self, AudioError> {
        let mut encoder = opus::Encoder::new(SAMPLE_RATE, opus::Channels::Mono, opus::Application::Voip)?;
        encoder.set_bitrate(opus::Bitrate::Bits(32_000))?;
        // In-band forward error correction: a lost packet can be rebuilt from the next.
        encoder.set_inband_fec(true)?;
        encoder.set_packet_loss_perc(10)?;
        Ok(Self {
            processor,
            encoder,
            pending: Vec::with_capacity(PACKET_SAMPLES),
            out: vec![0; 4000],
            muted: false,
            speaking: SpeakingDetector::default(),
            muted_speech: SpeakingDetector::default(),
            unreported: None,
            unreported_muted: None,
            recording: None,
        })
    }

    pub fn processor_name(&self) -> &'static str {
        self.processor.name()
    }

    /// What cleans the microphone, in order (`CaptureProcessor::describe`).
    pub fn processor_description(&self) -> String {
        self.processor.describe()
    }

    /// Another processing, from the next frame on (the microphone changed to PipeWire's echo-cancel source, say).
    pub fn set_processor(&mut self, processor: Box<dyn CaptureProcessor>) {
        self.processor = processor;
    }

    /// Whether what is sent has had its echo taken out by this pipeline.
    pub fn cancels_echo(&self) -> bool {
        self.processor.cancels_echo()
    }

    pub fn echo_report(&self) -> Option<EchoReport> {
        self.processor.echo_report()
    }

    /// Writes the far end as handed to the canceller (`far.wav`), the microphone as it came (`microphone.wav`) and
    /// what is sent, before muting (`sent.wav`) into `folder`, 48 kHz mono 16-bit, until the pipeline is dropped:
    /// three tracks on one timeline, from which the echo's delay, level and what the canceller took off can be read
    /// (`tests/audio_measure`, `recording`).
    pub fn record_to(&mut self, folder: &std::path::Path) -> std::io::Result<()> {
        std::fs::create_dir_all(folder)?;
        self.recording = Some(Recording { far: WavWriter::create(&folder.join("far.wav"))?, microphone: WavWriter::create(&folder.join("microphone.wav"))?, sent: WavWriter::create(&folder.join("sent.wav"))? });
        Ok(())
    }

    /// Muted, silence is sent (Opus makes it a few bytes), so the stream keeps its timing.
    pub fn set_muted(&mut self, muted: bool) {
        self.muted = muted;
    }

    /// The far end, for echo cancellation: every frame played to the speakers.
    pub fn far_end(&mut self, frame: &[f32]) {
        self.processor.process_render(frame);
        if let Some(recording) = &mut self.recording {
            recording.far.write(frame);
        }
    }

    /// One 10 ms frame from the microphone. Every second frame completes a packet.
    pub fn push(&mut self, frame: &[f32]) -> Result<Option<Encoded>, AudioError> {
        debug_assert_eq!(frame.len(), FRAME);
        let mut working = frame.to_vec();
        self.processor.process_capture(&mut working);
        if let Some(recording) = &mut self.recording {
            recording.microphone.write(frame);
            recording.sent.write(&working);
        }
        // Muted, the level is still read, for "You are muted"; what is sent is silence.
        let level = level_dbfs(&working);
        let mut speaking = if self.muted { self.speaking.stop() } else { self.speaking.update(level) };
        let mut muted_speech = if self.muted { self.muted_speech.update(level) } else { self.muted_speech.stop() };
        if self.muted {
            working.iter_mut().for_each(|sample| *sample = 0.0);
        }
        self.pending.extend_from_slice(&working);
        if self.pending.len() < PACKET_SAMPLES {
            self.unreported = self.unreported.or(speaking);
            self.unreported_muted = self.unreported_muted.or(muted_speech);
            return Ok(None);
        }
        let length = self.encoder.encode_float(&self.pending, &mut self.out)?;
        self.pending.clear();
        // A change in the first frame of the packet is reported with it too.
        speaking = speaking.or(self.unreported.take());
        muted_speech = muted_speech.or(self.unreported_muted.take());
        Ok(Some(Encoded { packet: self.out[..length].to_vec(), speaking, muted_speech }))
    }
}

/// One remote participant's audio: Opus packets in, 10 ms frames out.
pub struct PlaybackStream {
    decoder: opus::Decoder,
    decoded: Vec<f32>,
    frames: VecDeque<Vec<f32>>,
    last_sequence: Option<u16>,
    late_in_a_row: u32,
}

/// Late packets in a row after which a stream follows the new numbering.
const RESYNC_AFTER: u32 = 25;

impl PlaybackStream {
    pub fn new() -> Result<Self, AudioError> {
        Ok(Self { decoder: opus::Decoder::new(SAMPLE_RATE, opus::Channels::Mono)?, decoded: vec![0.0; 5760], frames: VecDeque::new(), last_sequence: None, late_in_a_row: 0 })
    }

    /// A packet as it arrived, with its RTP sequence number. A gap is concealed: the decoder rebuilds the missing
    /// packet from the next one's error correction where it can.
    pub fn push(&mut self, sequence: u16, payload: &[u8]) -> Result<(), AudioError> {
        if let Some(last) = self.last_sequence {
            let gap = sequence.wrapping_sub(last);
            if gap == 0 || gap > 0x8000 {
                // A repeat or a late packet: dropped. Many in a row mean the sender started again elsewhere (a new
                // connection's random first number): follow it.
                self.late_in_a_row += 1;
                if self.late_in_a_row < RESYNC_AFTER {
                    return Ok(());
                }
                self.last_sequence = None;
                self.late_in_a_row = 0;
                return self.push(sequence, payload);
            }
            self.late_in_a_row = 0;
            if gap > 1 && gap <= 4 {
                for missing in 1..gap {
                    let fec = missing == gap - 1;
                    let input: &[u8] = if fec { payload } else { &[] };
                    let samples = self.decoder.decode_float(input, &mut self.decoded[..PACKET_SAMPLES], fec)?;
                    self.queue(samples);
                }
            }
        }
        self.last_sequence = Some(sequence);
        let samples = self.decoder.decode_float(payload, &mut self.decoded, false)?;
        self.queue(samples);
        Ok(())
    }

    fn queue(&mut self, samples: usize) {
        for chunk in self.decoded[..samples].chunks(FRAME) {
            let mut frame = chunk.to_vec();
            frame.resize(FRAME, 0.0);
            self.frames.push_back(frame);
        }
        // More than a second behind: the oldest is dropped, so the delay does not grow.
        while self.frames.len() > 100 {
            self.frames.pop_front();
        }
    }

    /// The next 10 ms frame to play, if one is ready.
    pub fn pop(&mut self) -> Option<Vec<f32>> {
        self.frames.pop_front()
    }

    pub fn buffered_frames(&self) -> usize {
        self.frames.len()
    }
}

/// A test tone: a sine wave, frame by frame.
pub struct Tone {
    frequency: f32,
    amplitude: f32,
    position: u64,
}

impl Tone {
    pub fn new(frequency: f32, amplitude: f32) -> Self {
        Self { frequency, amplitude, position: 0 }
    }

    pub fn next_frame(&mut self) -> Vec<f32> {
        (0..FRAME)
            .map(|_| {
                let time = self.position as f32 / SAMPLE_RATE as f32;
                self.position += 1;
                (time * self.frequency * std::f32::consts::TAU).sin() * self.amplitude
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noise_frame(seed: &mut u32, amplitude: f32) -> Vec<f32> {
        (0..FRAME)
            .map(|_| {
                *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                ((*seed >> 8) as f32 / (1 << 24) as f32 * 2.0 - 1.0) * amplitude
            })
            .collect()
    }

    #[test]
    fn levels_are_in_dbfs() {
        assert!(level_dbfs(&[0.0; FRAME]) <= -95.0);
        let full = Tone::new(1000.0, 1.0).next_frame();
        assert!((level_dbfs(&full) + 3.0).abs() < 0.5, "a full-scale sine is about -3 dBFS");
    }

    #[test]
    fn a_tone_survives_encoding_and_decoding() {
        let mut capture = CapturePipeline::new(Box::new(Passthrough)).unwrap();
        let mut playback = PlaybackStream::new().unwrap();
        let mut tone = Tone::new(440.0, 0.5);
        let mut sequence = 0u16;
        for _ in 0..50 {
            if let Some(encoded) = capture.push(&tone.next_frame()).unwrap() {
                playback.push(sequence, &encoded.packet).unwrap();
                sequence = sequence.wrapping_add(1);
            }
        }
        let mut frames = Vec::new();
        while let Some(frame) = playback.pop() {
            frames.push(frame);
        }
        assert_eq!(frames.len(), 50, "every 10 ms comes back");
        let level = level_dbfs(&frames[40]);
        assert!(level > -12.0, "the tone is still there: {level} dBFS");
    }

    #[test]
    fn muted_sends_silence() {
        let mut capture = CapturePipeline::new(Box::new(Passthrough)).unwrap();
        capture.set_muted(true);
        let mut playback = PlaybackStream::new().unwrap();
        let mut tone = Tone::new(440.0, 0.5);
        for sequence in 0..20u16 {
            capture.push(&tone.next_frame()).unwrap();
            let encoded = capture.push(&tone.next_frame()).unwrap().unwrap();
            playback.push(sequence, &encoded.packet).unwrap();
        }
        while let Some(frame) = playback.pop() {
            assert!(level_dbfs(&frame) < -60.0);
        }
    }

    #[test]
    fn speech_while_muted_is_heard_but_not_sent() {
        let mut capture = CapturePipeline::new(Box::new(Passthrough)).unwrap();
        let mut tone = Tone::new(440.0, 0.5);
        let mut changes = Vec::new();
        capture.set_muted(true);
        for _ in 0..20 {
            let encoded = capture.push(&tone.next_frame()).unwrap();
            if let Some(Encoded { speaking, muted_speech, .. }) = encoded {
                changes.extend(speaking.map(|on| ("speaking", on)));
                changes.extend(muted_speech.map(|on| ("muted", on)));
            }
        }
        assert_eq!(changes, [("muted", true)], "heard after 100 ms, and nobody is told of speaking");
        // Unmuted, it is speaking as ever, and the muted speech stops.
        capture.set_muted(false);
        changes.clear();
        for _ in 0..20 {
            if let Some(Encoded { speaking, muted_speech, .. }) = capture.push(&tone.next_frame()).unwrap() {
                changes.extend(speaking.map(|on| ("speaking", on)));
                changes.extend(muted_speech.map(|on| ("muted", on)));
            }
        }
        assert_eq!(changes, [("muted", false), ("speaking", true)]);
    }

    /// Average level before and after, over the last 100 of 300 frames of white noise.
    fn suppression(processor: &mut dyn CaptureProcessor, amplitude: f32) -> (f32, f32) {
        let mut seed = 7;
        let (mut before, mut after) = (0.0, 0.0);
        for index in 0..300 {
            let mut frame = noise_frame(&mut seed, amplitude);
            let input = level_dbfs(&frame);
            processor.process_capture(&mut frame);
            if index >= 200 {
                before += input;
                after += level_dbfs(&frame);
            }
        }
        (before / 100.0, after / 100.0)
    }

    #[test]
    fn rnnoise_quietens_room_noise() {
        // Room noise, about -55 dBFS. RNNoise is trained on recorded noise, and synthetic white noise at other
        // levels is a poor measure of it (tests/audio_measure measures it on recorded noise).
        let (before, after) = suppression(&mut RnNoise::default(), 0.003);
        assert!(after < before - 6.0, "room noise loses at least 6 dB: {before} -> {after}");
    }

    #[cfg(feature = "apm")]
    #[test]
    fn the_webrtc_module_quietens_noise() {
        let mut module = WebRtcProcessing::with_settings(ApmSettings { noise_suppression: Some(ApmNoiseLevel::High), ..Default::default() }).unwrap();
        let (before, after) = suppression(&mut module, 0.01);
        assert!(after < before - 6.0, "noise loses at least 6 dB: {before} -> {after}");
    }

    #[test]
    fn the_default_cancels_echo_then_suppresses_noise() {
        assert_eq!(Processing::default(), Processing { echo_cancellation: EchoCancellation::Aec3, noise_suppression: true });
        assert_eq!(processor_for(Processing::default()).cancels_echo(), APM_BUILT_IN);
        let platform = processor_for(Processing::PLATFORM);
        assert!(!platform.cancels_echo());
        assert_eq!(platform.name(), "none");
        // Noise suppression off leaves the echo canceller on.
        let echo_only = processor_for(Processing { noise_suppression: false, ..Default::default() });
        assert_eq!(echo_only.cancels_echo(), APM_BUILT_IN);
    }

    #[test]
    fn echo_cancellation_and_noise_suppression_turn_off_each_on_its_own() {
        let chain = |echo_cancellation, noise_suppression| processor_for(Processing { echo_cancellation, noise_suppression }).describe();
        let module = if APM_BUILT_IN { "webrtc-apm then " } else { "" };
        assert_eq!(chain(EchoCancellation::Aec3, true), format!("{module}rnnoise"));
        assert_eq!(chain(EchoCancellation::Aec3, false), if APM_BUILT_IN { "webrtc-apm" } else { "none" });
        assert_eq!(chain(EchoCancellation::Off, true), "rnnoise");
        assert_eq!(chain(EchoCancellation::Off, false), "none");
        assert!(!processor_for(Processing { echo_cancellation: EchoCancellation::Off, noise_suppression: true }).cancels_echo());
    }

    #[test]
    fn a_recording_holds_three_tracks_on_one_timeline() {
        let folder = std::env::temp_dir().join(format!("vox-recording-{}", std::process::id()));
        {
            let mut capture = CapturePipeline::new(Box::new(Passthrough)).unwrap();
            capture.record_to(&folder).unwrap();
            let mut tone = Tone::new(440.0, 0.5);
            for _ in 0..30 {
                capture.far_end(&[0.25; FRAME]);
                capture.push(&tone.next_frame()).unwrap();
            }
        }
        for name in ["far.wav", "microphone.wav", "sent.wav"] {
            let bytes = std::fs::read(folder.join(name)).unwrap();
            assert_eq!(bytes.len(), 44 + 30 * FRAME * 2, "{name}");
            assert_eq!(&bytes[..4], b"RIFF");
            assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()) as usize, 30 * FRAME * 2, "{name}'s size is filled in");
        }
        let far = std::fs::read(folder.join("far.wav")).unwrap();
        assert_eq!(i16::from_le_bytes([far[44], far[45]]), 8192);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// A far-end tone played back into the microphone 30 ms later, at half its level: the default with the module
    /// takes most of it out once it has converged.
    #[cfg(feature = "apm")]
    #[test]
    fn the_default_with_the_module_cancels_an_echo() {
        let mut processor = processor_for(Processing::default());
        let mut seed = 3;
        let far: Vec<Vec<f32>> = (0..400).map(|_| noise_frame(&mut seed, 0.1)).collect();
        let (mut before, mut after) = (0.0, 0.0);
        for index in 0..far.len() {
            processor.process_render(&far[index]);
            let mut near: Vec<f32> = if index >= 3 { far[index - 3].iter().map(|sample| sample * 0.5).collect() } else { vec![0.0; FRAME] };
            let input = level_dbfs(&near);
            processor.process_capture(&mut near);
            if index >= 300 {
                before += input / 100.0;
                after += level_dbfs(&near) / 100.0;
            }
        }
        assert!(after < before - 20.0, "the echo loses at least 20 dB: {before} -> {after}");
    }

    #[test]
    fn lost_packets_are_concealed() {
        let mut capture = CapturePipeline::new(Box::new(Passthrough)).unwrap();
        let mut playback = PlaybackStream::new().unwrap();
        let mut tone = Tone::new(440.0, 0.5);
        let mut packets = Vec::new();
        for _ in 0..20 {
            if let Some(encoded) = capture.push(&tone.next_frame()).unwrap() {
                packets.push(encoded.packet);
            }
        }
        for (sequence, packet) in packets.iter().enumerate() {
            if sequence == 5 {
                continue;
            }
            playback.push(sequence as u16, packet).unwrap();
        }
        assert_eq!(playback.buffered_frames(), 20, "the lost packet's 20 ms are filled in");
    }

    #[test]
    fn a_new_numbering_is_followed() {
        let mut capture = CapturePipeline::new(Box::new(Passthrough)).unwrap();
        let mut playback = PlaybackStream::new().unwrap();
        let mut tone = Tone::new(440.0, 0.5);
        let mut packets = Vec::new();
        for _ in 0..80 {
            if let Some(encoded) = capture.push(&tone.next_frame()).unwrap() {
                packets.push(encoded.packet);
            }
        }
        playback.push(40_000, &packets[0]).unwrap();
        // The sender starts again at a lower number: after a while, its packets play.
        for (index, packet) in packets[1..].iter().enumerate() {
            playback.push(100 + index as u16, packet).unwrap();
        }
        assert!(playback.buffered_frames() > 20, "the new numbering plays: {}", playback.buffered_frames());
    }

    #[test]
    fn speaking_turns_on_after_100_ms_and_off_after_a_second() {
        let mut detector = SpeakingDetector::default();
        // A click is not speech.
        for _ in 0..5 {
            assert_eq!(detector.update(-20.0), None);
        }
        assert_eq!(detector.update(-80.0), None);
        for _ in 0..SPEAKING_ON_FRAMES - 1 {
            assert_eq!(detector.update(-30.0), None);
        }
        assert_eq!(detector.update(-30.0), Some(true));
        // Between the thresholds it stays on, however long.
        for _ in 0..500 {
            assert_eq!(detector.update(-50.0), None);
        }
        for _ in 0..SPEAKING_OFF_FRAMES - 1 {
            assert_eq!(detector.update(-70.0), None);
        }
        assert_eq!(detector.update(-70.0), Some(false));
        assert_eq!(detector.stop(), None);
    }

    #[test]
    fn muting_stops_speaking_at_once() {
        let mut capture = CapturePipeline::new(Box::new(Passthrough)).unwrap();
        let mut tone = Tone::new(440.0, 0.3);
        let mut changes = Vec::new();
        for index in 0..60 {
            capture.set_muted(index >= 40);
            if let Some(change) = capture.push(&tone.next_frame()).unwrap().and_then(|encoded| encoded.speaking) {
                changes.push((index, change));
            }
        }
        assert_eq!(changes, vec![(9, true), (41, false)], "on after 100 ms, off with the first muted packet");
    }

    #[cfg(feature = "apm")]
    #[test]
    fn the_webrtc_module_processes_frames() {
        let mut module = WebRtcProcessing::new().unwrap();
        let mut tone = Tone::new(300.0, 0.3);
        for _ in 0..100 {
            let far = tone.next_frame();
            module.process_render(&far);
            let mut near: Vec<f32> = far.iter().map(|sample| sample * 0.5).collect();
            module.process_capture(&mut near);
        }
    }
}
