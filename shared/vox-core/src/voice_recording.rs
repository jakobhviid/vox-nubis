//! Recording a voice message from the composer, the same on every app (SPEC.md, "Voice messages"; DESIGN.md, "The
//! composer"; docs/mac-design.md, "The composer"): the file's type and name, the limits, the words, and the recorder's
//! states. The apps record with their platform's API (GStreamer on Linux, AVFoundation on the Mac), each in its own
//! format (`vox_linux::recording`, the Mac's `VoiceRecorderModel`), play the recording back with their players, and post
//! it through the outbox as a voice message (`conversation::Command::SendVoiceMessage`), which Talk shows as a player
//! (`talk_api::files::VOICE_MESSAGE`).
//!
//! **Named `.mp3`** ([`FileType::Mp3`]; ARCHITECTURE.md, "Voice messages"): Talk takes a file as a voice message only
//! by its name, `.mp3` or `.wav`. Linux records MP3 (`lamemp3enc`, 64 kbit/s); the Mac records AAC in an MPEG-4
//! container named `.mp3`, as Talk's own iOS and Android apps do, since macOS has no MP3 encoder. Both are about 480 KB
//! a minute, 4.8 MB at the longest ([`LONGEST`]). Linux falls back to WAV ([`FileType::Wav`]) where GStreamer has no
//! MP3 encoder.
//!
//! **The states** ([`State`]): idle; recording, either held (the button is held down, and letting go stops) or
//! started by a click (Stop, the button again, stops it); finishing (the file being closed); review (played back, then
//! sent or deleted); sending (handed to the outbox); failed (the microphone did not open or stopped, or the file could
//! not be written). A press shorter than [`HOLD`] is a click, so the same button records while held and records
//! hands-free when clicked, as Talk's web client and Messages record. The app calls the recorder with each event and
//! does the [`Step`] it answers; words to show once (a toast, and what a screen reader hears) wait in
//! [`Recorder::take_notice`], marked where they are only for a screen reader (the recording ready for review, deleted).
//!
//! **Not during a call:** the call has the microphone, so recording is refused while this client is in a call or on
//! its way in, and a call joined while recording stops the recording into review, keeping what was said.

use crate::i18n::{fill, tr, tr_n};
use std::time::Duration;

/// What a recording's file is to Talk: its extension, by which Nextcloud gives it a type Talk takes as a voice message
/// (`talk_api::files::VOICE_MESSAGE_TYPES`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FileType {
    /// What both apps record: MP3 on Linux, AAC in MPEG-4 on the Mac, as Talk's mobile apps name theirs.
    #[default]
    Mp3,
    /// Linux's fallback, where GStreamer has no MP3 encoder.
    Wav,
}

impl FileType {
    pub fn extension(self) -> &'static str {
        match self {
            FileType::Mp3 => "mp3",
            FileType::Wav => "wav",
        }
    }

    /// The type Nextcloud gives a file of that name.
    pub fn content_type(self) -> &'static str {
        match self {
            FileType::Mp3 => "audio/mpeg",
            FileType::Wav => "audio/wav",
        }
    }
}

/// The longest recording: it stops by itself there, into review.
pub const LONGEST: Duration = Duration::from_secs(10 * 60);
/// A recording shorter than this is a slip, not a message: it is deleted with a word on how to record.
pub const SHORTEST: Duration = Duration::from_secs(1);
/// A press held this long records while held; a shorter one is a click, and recording goes on hands-free.
pub const HOLD: Duration = Duration::from_millis(400);
/// How often the time and the level are drawn while recording (and nothing at all otherwise).
pub const TICK: Duration = Duration::from_millis(100);
/// From the last this long, the time says what is left.
pub const LEFT_FROM: Duration = Duration::from_secs(30);
/// The level meter's empty end, in dBFS; its full end is 0.
pub const METER_FLOOR_DBFS: f32 = -50.0;

/// How the platform recorded nothing (its words to the log; these to the person).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    /// No microphone is there.
    NoMicrophone,
    /// One is there, and did not open.
    NotOpened,
    /// The system or the person does not let Vox Nubis use the microphone.
    NotAllowed,
    /// It opened, then stopped (unplugged, taken).
    Stopped,
    /// The file could not be written or closed.
    NotSaved,
}

impl Failure {
    pub fn words(self) -> String {
        match self {
            // Translators: why a voice message could not be recorded.
            Failure::NoMicrophone => tr("No microphone was found.").to_string(),
            // Translators: why a voice message could not be recorded.
            Failure::NotOpened => tr("The microphone could not be opened.").to_string(),
            // Translators: why a voice message could not be recorded.
            Failure::NotAllowed => tr("Vox Nubis is not allowed to use the microphone. Allow it in the system's settings, then try again.").to_string(),
            // Translators: why a voice message could not be recorded.
            Failure::Stopped => tr("The microphone stopped while recording.").to_string(),
            // Translators: why a voice message could not be recorded.
            Failure::NotSaved => tr("The recording could not be saved.").to_string(),
        }
    }
}

/// Where the recorder is. `*_ms` are times on the app's clock that only goes forward, in milliseconds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    /// Recording since `started_ms`; `held`: the button is held down, and letting it go stops.
    Recording { started_ms: u64, held: bool },
    /// Stopped after `length`; the file is being closed.
    Finishing { length: Duration },
    /// Ready to play back, send or delete.
    Review { length: Duration },
    /// Handed to the outbox.
    Sending,
    Failed { reason: String },
}

/// What the app does now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Nothing,
    /// Open the microphone and record into a new file.
    Start,
    /// Stop recording and close the file; then [`Recorder::finished`] with its length, or [`Recorder::failed`].
    Stop,
    /// Stop recording if it records, and delete the file (once closed, if it is closing).
    Discard,
    /// Post the file as a voice message, then [`Recorder::sent`].
    Send,
}

/// Words to say once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub text: String,
    /// Shown (a toast, a notice), which a screen reader hears too; else only heard, as what it says is in sight.
    pub shown: bool,
}

/// The recorder's rules for one composer.
#[derive(Debug)]
pub struct Recorder {
    state: State,
    pressed_ms: u64,
    notice: Option<Notice>,
}

impl Default for Recorder {
    fn default() -> Self {
        Recorder { state: State::Idle, pressed_ms: 0, notice: None }
    }
}

impl Recorder {
    pub fn state(&self) -> &State {
        &self.state
    }

    /// The composer gives way to the recorder: anything but idle.
    pub fn busy(&self) -> bool {
        self.state != State::Idle
    }

    /// The record button pressed (a mouse button or a finger down). `in_call`: this client is in a call or joining one.
    pub fn press(&mut self, now_ms: u64, in_call: bool) -> Step {
        match self.state {
            State::Idle | State::Failed { .. } => {
                if in_call {
                    self.tell(in_call_refusal());
                    return Step::Nothing;
                }
                self.pressed_ms = now_ms;
                self.state = State::Recording { started_ms: now_ms, held: true };
                Step::Start
            }
            // Started by a click: pressed again, it stops.
            State::Recording { held: false, .. } => self.stop(now_ms),
            _ => Step::Nothing,
        }
    }

    /// The record button let go. Held past [`HOLD`], it stops; sooner, it was a click and recording goes on.
    pub fn release(&mut self, now_ms: u64) -> Step {
        match self.state {
            State::Recording { started_ms, held: true } => {
                if now_ms.saturating_sub(self.pressed_ms) < HOLD.as_millis() as u64 {
                    self.state = State::Recording { started_ms, held: false };
                    Step::Nothing
                } else {
                    self.stop(now_ms)
                }
            }
            _ => Step::Nothing,
        }
    }

    /// The record button activated without a press and a release of its own (the keyboard, a screen reader): a click.
    pub fn click(&mut self, now_ms: u64, in_call: bool) -> Step {
        match self.press(now_ms, in_call) {
            Step::Start => {
                self.release(now_ms);
                Step::Start
            }
            step => step,
        }
    }

    /// Stop, the recorder's own button: to review.
    pub fn stop_button(&mut self, now_ms: u64) -> Step {
        match self.state {
            State::Recording { .. } => self.stop(now_ms),
            _ => Step::Nothing,
        }
    }

    fn stop(&mut self, now_ms: u64) -> Step {
        let State::Recording { started_ms, .. } = self.state else { return Step::Nothing };
        let length = Duration::from_millis(now_ms.saturating_sub(started_ms)).min(LONGEST);
        self.state = State::Finishing { length };
        Step::Stop
    }

    /// Time passed while recording ([`TICK`]): it stops at [`LONGEST`], and when a call starts.
    pub fn tick(&mut self, now_ms: u64, in_call: bool) -> Step {
        let State::Recording { started_ms, .. } = self.state else { return Step::Nothing };
        if Duration::from_millis(now_ms.saturating_sub(started_ms)) >= LONGEST {
            // Translators: said when a voice message stopped recording at its longest. {count} is in minutes.
            self.tell(fill(tr_n("A voice message is at most {count} minute long. Send it or delete it.", "A voice message is at most {count} minutes long. Send it or delete it.", LONGEST.as_secs() / 60), &[("count", &(LONGEST.as_secs() / 60))]));
            return self.stop(now_ms);
        }
        if in_call {
            // Translators: said when joining a call stopped the voice message being recorded.
            self.tell(tr("The recording stopped for the call. Send it or delete it when you are ready.").to_string());
            return self.stop(now_ms);
        }
        Step::Nothing
    }

    /// The file is closed, and holds `length` of sound (the platform's measure, else the recorder's own).
    pub fn finished(&mut self, length: Option<Duration>) -> Step {
        let State::Finishing { length: counted } = self.state else {
            // Deleted while it was being closed.
            return Step::Discard;
        };
        let length = length.unwrap_or(counted);
        if length < SHORTEST {
            self.state = State::Idle;
            // Translators: said when the record button was let go too soon, so nothing was recorded.
            self.tell(tr("Too short to send. Hold the button while you speak, or click it to start and again to stop.").to_string());
            return Step::Discard;
        }
        self.state = State::Review { length };
        // Translators: said by a screen reader when a voice message was recorded. {time} is its length (0:12).
        self.whisper(fill(tr("Voice message recorded, {time}. Play it, send it or delete it."), &[("time", &crate::playing::clock(length))]));
        Step::Nothing
    }

    /// Nothing was recorded, or the file was lost.
    pub fn failed(&mut self, failure: Failure) -> Step {
        let reason = failure.words();
        self.tell(reason.clone());
        self.state = State::Failed { reason };
        Step::Discard
    }

    /// Delete (or Escape): the recording goes, whatever it was doing, and nothing is sent.
    pub fn cancel(&mut self) -> Step {
        match std::mem::replace(&mut self.state, State::Idle) {
            State::Idle => Step::Nothing,
            State::Failed { .. } => Step::Nothing,
            // Handed over already: the outbox has it.
            State::Sending => Step::Nothing,
            State::Recording { .. } | State::Finishing { .. } | State::Review { .. } => {
                // Translators: said by a screen reader when a voice message was deleted before it was sent.
                self.whisper(tr("Voice message deleted").to_string());
                Step::Discard
            }
        }
    }

    /// Send, in review.
    pub fn send(&mut self) -> Step {
        match self.state {
            State::Review { .. } => {
                self.state = State::Sending;
                Step::Send
            }
            _ => Step::Nothing,
        }
    }

    /// The outbox has it: the composer comes back.
    pub fn sent(&mut self) {
        if self.state == State::Sending {
            self.state = State::Idle;
        }
    }

    /// Words to show and say once, since last asked.
    pub fn take_notice(&mut self) -> Option<Notice> {
        self.notice.take()
    }

    fn tell(&mut self, text: String) {
        self.notice = Some(Notice { text, shown: true });
    }

    fn whisper(&mut self, text: String) {
        self.notice = Some(Notice { text, shown: false });
    }

    /// How long it has recorded, or the recording's length.
    pub fn elapsed(&self, now_ms: u64) -> Duration {
        match self.state {
            State::Recording { started_ms, .. } => Duration::from_millis(now_ms.saturating_sub(started_ms)).min(LONGEST),
            State::Finishing { length } | State::Review { length } => length,
            _ => Duration::ZERO,
        }
    }

    /// The time beside the meter: 0:12, then what is left in the last [`LEFT_FROM`].
    pub fn shown_time(&self, now_ms: u64) -> String {
        let elapsed = self.elapsed(now_ms);
        if matches!(self.state, State::Recording { .. }) && elapsed + LEFT_FROM > LONGEST {
            let left = LONGEST.saturating_sub(elapsed);
            // Translators: beside a voice message being recorded, near its longest: {time} is the time left (0:25).
            return fill(tr("{time} left"), &[("time", &crate::playing::clock(left + Duration::from_millis(999)))]);
        }
        crate::playing::clock(elapsed)
    }
}

/// Why recording is refused during a call.
pub fn in_call_refusal() -> String {
    // Translators: said when the record button is pressed during a call.
    tr("You cannot record a voice message during a call, as the call is using the microphone.").to_string()
}

/// The level meter's fill, 0 to 1, for a level in dBFS (the loudest of the last tick).
pub fn meter(dbfs: f32) -> f64 {
    if !dbfs.is_finite() {
        return 0.0;
    }
    f64::from(((dbfs - METER_FLOOR_DBFS) / -METER_FLOOR_DBFS).clamp(0.0, 1.0))
}

/// The recording's file name, as it shows in the person's Talk folder: "Voice message 2026-12-26 14-05-09.mp3", at
/// `now` (seconds since 1970) on the clock of the system's time zone, `offset` seconds from UTC then, with the
/// extension of `file_type`. No character a file name may not hold (a slash, a colon) is left in a translation.
pub fn file_name(now: i64, offset: i64, file_type: FileType) -> String {
    let local = now + offset;
    let (year, month, day) = civil_date(local.div_euclid(86_400));
    let seconds = local.rem_euclid(86_400);
    let date = format!("{year:04}-{month:02}-{day:02}");
    let time = format!("{:02}-{:02}-{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60);
    // Translators: a voice message's file name, without its extension. {date} is 2026-12-26 and {time} 14-05-09.
    // Keep out slashes and colons.
    let name = fill(tr("Voice message {date} {time}"), &[("date", &date), ("time", &time)]);
    let name: String = name.chars().map(|character| if matches!(character, '/' | '\\' | ':' | '\0') || character.is_control() { '-' } else { character }).collect();
    format!("{}.{}", name.trim(), file_type.extension())
}

/// The date of a day counted from 1970-01-01 (Howard Hinnant's `civil_from_days`).
fn civil_date(days: i64) -> (i64, u32, u32) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = (day_of_year - (153 * month_index + 2) / 5 + 1) as u32;
    let month = if month_index < 10 { month_index + 3 } else { month_index - 9 } as u32;
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// The recorder's fixed words, for the apps' controls and what a screen reader calls them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Words {
    /// The composer's button, and its tooltip.
    pub record: String,
    pub record_tooltip: String,
    pub stop: String,
    pub delete: String,
    pub send: String,
    pub play: String,
    pub pause: String,
    /// What the meter is called.
    pub level: String,
    /// Said as recording starts.
    pub recording: String,
}

pub fn words() -> Words {
    Words {
        // Translators: the composer's microphone button, which records a voice message.
        record: tr("Record Voice Message").to_string(),
        // Translators: the tooltip of the composer's microphone button.
        record_tooltip: tr("Record Voice Message: hold to talk, or click to start and stop").to_string(),
        // Translators: the button that stops recording a voice message, to listen to it before sending.
        stop: tr("Stop Recording").to_string(),
        // Translators: the button that throws a voice message away, while recording or before sending it.
        delete: tr("Delete Voice Message").to_string(),
        // Translators: the button that sends a recorded voice message.
        send: tr("Send Voice Message").to_string(),
        // Translators: the button that plays a recorded voice message back before it is sent.
        play: tr("Play Recording").to_string(),
        // Translators: the button that pauses a recorded voice message played back before it is sent.
        pause: tr("Pause Recording").to_string(),
        // Translators: what a screen reader calls the microphone's level meter while recording a voice message.
        level: tr("Microphone level").to_string(),
        // Translators: said by a screen reader as a voice message starts recording.
        recording: tr("Recording a voice message. Escape deletes it.").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_press_records_until_let_go_then_reviews() {
        let mut recorder = Recorder::default();
        assert_eq!(recorder.press(1_000, false), Step::Start);
        assert_eq!(recorder.state(), &State::Recording { started_ms: 1_000, held: true });
        assert_eq!(recorder.release(4_500), Step::Stop);
        assert_eq!(recorder.state(), &State::Finishing { length: Duration::from_millis(3_500) });
        assert_eq!(recorder.finished(Some(Duration::from_millis(3_480))), Step::Nothing);
        assert_eq!(recorder.state(), &State::Review { length: Duration::from_millis(3_480) });
        assert_eq!(recorder.take_notice(), Some(Notice { text: "Voice message recorded, 0:03. Play it, send it or delete it.".into(), shown: false }));
        assert_eq!(recorder.send(), Step::Send);
        assert_eq!(recorder.state(), &State::Sending);
        recorder.sent();
        assert!(!recorder.busy());
    }

    #[test]
    fn a_click_records_hands_free_until_stopped() {
        let mut recorder = Recorder::default();
        assert_eq!(recorder.press(0, false), Step::Start);
        assert_eq!(recorder.release(150), Step::Nothing);
        assert_eq!(recorder.state(), &State::Recording { started_ms: 0, held: false });
        assert_eq!(recorder.tick(5_000, false), Step::Nothing);
        // The button again, or Stop.
        assert_eq!(recorder.press(8_000, false), Step::Stop);
        assert_eq!(recorder.release(8_100), Step::Nothing);
        assert_eq!(recorder.finished(None), Step::Nothing);
        assert_eq!(recorder.state(), &State::Review { length: Duration::from_secs(8) });

        let mut keyboard = Recorder::default();
        assert_eq!(keyboard.click(0, false), Step::Start);
        assert_eq!(keyboard.state(), &State::Recording { started_ms: 0, held: false });
        assert_eq!(keyboard.stop_button(2_000), Step::Stop);
        assert_eq!(keyboard.click(2_100, false), Step::Nothing);
    }

    #[test]
    fn too_short_is_deleted_with_words_on_how() {
        let mut recorder = Recorder::default();
        recorder.press(0, false);
        recorder.release(100);
        assert_eq!(recorder.stop_button(600), Step::Stop);
        assert_eq!(recorder.finished(None), Step::Discard);
        assert_eq!(recorder.state(), &State::Idle);
        assert!(recorder.take_notice().unwrap().text.starts_with("Too short to send."));
    }

    #[test]
    fn cancel_sends_nothing_from_any_state() {
        for at in ["recording", "finishing", "review"] {
            let mut recorder = Recorder::default();
            recorder.press(0, false);
            if at != "recording" {
                recorder.release(5_000);
            }
            if at == "review" {
                recorder.finished(None);
            }
            assert_eq!(recorder.cancel(), Step::Discard, "{at}");
            assert_eq!(recorder.state(), &State::Idle);
            assert_eq!(recorder.send(), Step::Nothing);
            assert_eq!(recorder.take_notice(), Some(Notice { text: "Voice message deleted".into(), shown: false }));
        }
        // A file closing after its recording was deleted is deleted too.
        let mut recorder = Recorder::default();
        recorder.press(0, false);
        recorder.release(5_000);
        recorder.cancel();
        assert_eq!(recorder.finished(Some(Duration::from_secs(5))), Step::Discard);
        assert_eq!(recorder.state(), &State::Idle);
    }

    #[test]
    fn a_call_refuses_recording_and_stops_one_into_review() {
        let mut recorder = Recorder::default();
        assert_eq!(recorder.press(0, true), Step::Nothing);
        assert_eq!(recorder.release(100), Step::Nothing);
        assert_eq!(recorder.click(200, true), Step::Nothing);
        assert_eq!(recorder.state(), &State::Idle);
        assert_eq!(recorder.take_notice(), Some(Notice { text: in_call_refusal(), shown: true }));

        recorder.click(1_000, false);
        assert_eq!(recorder.tick(4_000, true), Step::Stop);
        assert!(recorder.take_notice().unwrap().text.starts_with("The recording stopped for the call."));
        recorder.finished(None);
        assert_eq!(recorder.state(), &State::Review { length: Duration::from_secs(3) });
    }

    #[test]
    fn it_stops_at_the_longest_and_says_what_is_left_before() {
        let mut recorder = Recorder::default();
        recorder.click(0, false);
        let longest = LONGEST.as_millis() as u64;
        assert_eq!(recorder.shown_time(65_000), "1:05");
        assert_eq!(recorder.shown_time(longest - 25_000), "0:25 left");
        assert_eq!(recorder.tick(longest - 1, false), Step::Nothing);
        assert_eq!(recorder.tick(longest + 300, false), Step::Stop);
        assert_eq!(recorder.take_notice().map(|notice| notice.text).as_deref(), Some("A voice message is at most 10 minutes long. Send it or delete it."));
        assert_eq!(recorder.state(), &State::Finishing { length: LONGEST });
        recorder.finished(None);
        assert_eq!(recorder.shown_time(longest + 10_000), "10:00");
    }

    #[test]
    fn a_failure_is_said_and_another_press_tries_again() {
        let mut recorder = Recorder::default();
        recorder.press(0, false);
        assert_eq!(recorder.failed(Failure::NotAllowed), Step::Discard);
        assert!(matches!(recorder.state(), State::Failed { .. }));
        assert!(recorder.take_notice().unwrap().text.starts_with("Vox Nubis is not allowed"));
        assert_eq!(recorder.press(10, false), Step::Start);
        recorder.failed(Failure::NoMicrophone);
        assert_eq!(recorder.cancel(), Step::Nothing);
        assert_eq!(recorder.state(), &State::Idle);
    }

    #[test]
    fn the_file_is_named_by_the_local_time_as_an_mp3() {
        // 2026-12-26 13:05:09 UTC, an hour east.
        assert_eq!(file_name(1_798_290_309, 3600, FileType::default()), "Voice message 2026-12-26 14-05-09.mp3");
        assert_eq!(file_name(0, 0, FileType::Mp3), "Voice message 1970-01-01 00-00-00.mp3");
        assert_eq!(file_name(951_782_400, 0, FileType::Mp3), "Voice message 2000-02-29 00-00-00.mp3");
        assert_eq!(file_name(-1, 0, FileType::Mp3), "Voice message 1969-12-31 23-59-59.mp3");
        // Linux's fallback.
        assert_eq!(file_name(0, 0, FileType::Wav), "Voice message 1970-01-01 00-00-00.wav");
        // Each is a type Talk takes as a voice message.
        for file_type in [FileType::Mp3, FileType::Wav] {
            assert!(talk_api::files::VOICE_MESSAGE_TYPES.contains(&file_type.content_type()), "{file_type:?}");
        }
    }

    #[test]
    fn the_meter_fills_from_the_floor_to_full_scale() {
        assert_eq!(meter(-80.0), 0.0);
        assert_eq!(meter(METER_FLOOR_DBFS), 0.0);
        assert_eq!(meter(-25.0), 0.5);
        assert_eq!(meter(3.0), 1.0);
        assert_eq!(meter(f32::NEG_INFINITY), 0.0);
        assert_eq!(meter(f32::NAN), 0.0);
    }
}
