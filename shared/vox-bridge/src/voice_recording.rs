//! Recording a voice message on the Mac (docs/mac-design.md, "The composer"): `vox_core::voice_recording`'s rules as
//! Swift calls them. The recorder's states and steps ([`VoiceRecorder`]), its format and limits
//! ([`voice_recording_format`]), the file's name ([`voice_message_name`]), the meter ([`voice_recording_meter`]) and
//! its words ([`voice_recorder_words`]), so the Mac says what Linux says. Swift records with AVFoundation and sends
//! the file with `Conversation::send_voice_message`.

use std::sync::Mutex;
use std::time::Duration;

use vox_core::voice_recording::{self, Failure, Recorder, State, Step};

use crate::timeline::locked;

/// Where the recorder is (`vox_core::voice_recording::State`); lengths in milliseconds.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum RecorderState {
    Idle,
    Recording { held: bool },
    Finishing { length_ms: u64 },
    Review { length_ms: u64 },
    Sending,
    Failed { reason: String },
}

impl From<&State> for RecorderState {
    fn from(state: &State) -> Self {
        match state {
            State::Idle => RecorderState::Idle,
            State::Recording { held, .. } => RecorderState::Recording { held: *held },
            State::Finishing { length } => RecorderState::Finishing { length_ms: length.as_millis() as u64 },
            State::Review { length } => RecorderState::Review { length_ms: length.as_millis() as u64 },
            State::Sending => RecorderState::Sending,
            State::Failed { reason } => RecorderState::Failed { reason: reason.clone() },
        }
    }
}

/// What Swift does now (`vox_core::voice_recording::Step`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RecorderStep {
    Nothing,
    Start,
    Stop,
    Discard,
    Send,
}

impl From<Step> for RecorderStep {
    fn from(step: Step) -> Self {
        match step {
            Step::Nothing => RecorderStep::Nothing,
            Step::Start => RecorderStep::Start,
            Step::Stop => RecorderStep::Stop,
            Step::Discard => RecorderStep::Discard,
            Step::Send => RecorderStep::Send,
        }
    }
}

/// How the recording failed (`vox_core::voice_recording::Failure`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RecorderFailure {
    NoMicrophone,
    NotOpened,
    NotAllowed,
    Stopped,
    NotSaved,
}

impl From<RecorderFailure> for Failure {
    fn from(failure: RecorderFailure) -> Self {
        match failure {
            RecorderFailure::NoMicrophone => Failure::NoMicrophone,
            RecorderFailure::NotOpened => Failure::NotOpened,
            RecorderFailure::NotAllowed => Failure::NotAllowed,
            RecorderFailure::Stopped => Failure::Stopped,
            RecorderFailure::NotSaved => Failure::NotSaved,
        }
    }
}

/// Words to say once (`vox_core::voice_recording::Notice`): `shown` in a notice, else only to VoiceOver.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RecorderNotice {
    pub text: String,
    pub shown: bool,
}

/// One composer's recorder. `now_ms`: any clock that only goes forward. `in_call`: this client is in a call or
/// joining one.
#[derive(uniffi::Object, Default)]
pub struct VoiceRecorder {
    recorder: Mutex<Recorder>,
}

#[uniffi::export]
impl VoiceRecorder {
    #[uniffi::constructor]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn state(&self) -> RecorderState {
        locked(&self.recorder).state().into()
    }

    pub fn press(&self, now_ms: u64, in_call: bool) -> RecorderStep {
        locked(&self.recorder).press(now_ms, in_call).into()
    }

    pub fn release(&self, now_ms: u64) -> RecorderStep {
        locked(&self.recorder).release(now_ms).into()
    }

    /// Activated by the keyboard or VoiceOver: a click.
    pub fn click(&self, now_ms: u64, in_call: bool) -> RecorderStep {
        locked(&self.recorder).click(now_ms, in_call).into()
    }

    pub fn stop_button(&self, now_ms: u64) -> RecorderStep {
        locked(&self.recorder).stop_button(now_ms).into()
    }

    pub fn tick(&self, now_ms: u64, in_call: bool) -> RecorderStep {
        locked(&self.recorder).tick(now_ms, in_call).into()
    }

    /// The file is closed; `length_ms` as AVFoundation measured it, where it did.
    pub fn finished(&self, length_ms: Option<u64>) -> RecorderStep {
        locked(&self.recorder).finished(length_ms.map(Duration::from_millis)).into()
    }

    pub fn failed(&self, failure: RecorderFailure) -> RecorderStep {
        locked(&self.recorder).failed(failure.into()).into()
    }

    pub fn cancel(&self) -> RecorderStep {
        locked(&self.recorder).cancel().into()
    }

    pub fn send(&self) -> RecorderStep {
        locked(&self.recorder).send().into()
    }

    pub fn sent(&self) {
        locked(&self.recorder).sent();
    }

    /// Words to show and say once (a notice, and VoiceOver).
    pub fn take_notice(&self) -> Option<RecorderNotice> {
        locked(&self.recorder).take_notice().map(|notice| RecorderNotice { text: notice.text, shown: notice.shown })
    }

    /// The time beside the meter: 0:12, then what is left near the end.
    pub fn shown_time(&self, now_ms: u64) -> String {
        locked(&self.recorder).shown_time(now_ms)
    }
}

/// The format to record in, and the limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct RecordingFormat {
    pub sample_rate: u32,
    pub channels: u16,
    pub bits: u16,
    pub longest_ms: u64,
    pub tick_ms: u64,
}

#[uniffi::export]
pub fn voice_recording_format() -> RecordingFormat {
    RecordingFormat {
        sample_rate: voice_recording::SAMPLE_RATE,
        channels: voice_recording::CHANNELS,
        bits: voice_recording::BITS,
        longest_ms: voice_recording::LONGEST.as_millis() as u64,
        tick_ms: voice_recording::TICK.as_millis() as u64,
    }
}

/// The recording's file name at `now` (seconds since 1970), `offset` seconds from UTC (Foundation's `TimeZone`).
#[uniffi::export]
pub fn voice_message_name(now: i64, offset: i64) -> String {
    voice_recording::file_name(now, offset)
}

/// The meter's fill, 0 to 1, for a level in dBFS.
#[uniffi::export]
pub fn voice_recording_meter(dbfs: f32) -> f64 {
    voice_recording::meter(dbfs)
}

/// Why recording is refused during a call, for the button's help while one runs.
#[uniffi::export]
pub fn voice_recording_refusal() -> String {
    voice_recording::in_call_refusal()
}

/// The recorder's fixed words (`vox_core::voice_recording::Words`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RecorderWords {
    pub record: String,
    pub record_tooltip: String,
    pub stop: String,
    pub delete: String,
    pub send: String,
    pub play: String,
    pub pause: String,
    pub level: String,
    pub recording: String,
}

#[uniffi::export]
pub fn voice_recorder_words() -> RecorderWords {
    let words = voice_recording::words();
    RecorderWords { record: words.record, record_tooltip: words.record_tooltip, stop: words.stop, delete: words.delete, send: words.send, play: words.play, pause: words.pause, level: words.level, recording: words.recording }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recorder_crosses_to_swift() {
        let recorder = VoiceRecorder::new();
        assert_eq!(recorder.click(0, false), RecorderStep::Start);
        assert_eq!(recorder.state(), RecorderState::Recording { held: false });
        assert_eq!(recorder.stop_button(2_500), RecorderStep::Stop);
        assert_eq!(recorder.finished(Some(2_400)), RecorderStep::Nothing);
        assert_eq!(recorder.state(), RecorderState::Review { length_ms: 2_400 });
        assert_eq!(recorder.send(), RecorderStep::Send);
        recorder.sent();
        assert_eq!(recorder.state(), RecorderState::Idle);
        assert_eq!(recorder.press(0, true), RecorderStep::Nothing);
        assert_eq!(recorder.take_notice(), Some(RecorderNotice { text: voice_recording_refusal(), shown: true }));
        assert!(voice_message_name(0, 0).ends_with(".wav"));
        assert_eq!(voice_recording_format().sample_rate, 24_000);
    }
}
