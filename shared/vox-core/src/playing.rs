//! Videos and sound files played in the app (ARCHITECTURE.md, "Playing videos"), what every platform's player shares:
//! which files play, how a file is fetched (streamed in ranges, or fetched whole when small and the server sends no
//! ranges), where a file fetched whole is kept while it plays, its container as the platform's player cares, and what
//! the player says when it cannot play.
//!
//! The bytes come through the core's client ([`talk_api::Client::read_file_from`]): a range request from any offset,
//! the credentials in a header and the certificate trusted as for every other request, never the app password in an
//! address. Linux feeds them to GStreamer; the Mac's resource loader hands them to AVFoundation (`vox-bridge`'s
//! `playing`).

use crate::i18n::{fill, tr};
use talk_api::rich::FileRef;

/// The largest file fetched whole where the server sends no part of it (no range requests): larger, it is not played
/// here, as fetching gigabytes before the first picture would be no player at all, and the cache would hold them.
pub const FETCH_LIMIT: u64 = 50 * 1024 * 1024;

/// The folder, under the account's cache, where a file fetched whole waits while it plays: one at a time, emptied as
/// the player closes and before the next opens, so no copy stays behind.
pub const PLAYING_FOLDER: &str = "playing";

/// The most the folder of files fetched to open elsewhere or to drag out keeps (Open With… of a large video fetches it
/// whole): past it, the oldest go at the next start, and anything older than [`FETCHED_DAYS`] goes anyway. An app
/// that has a file open keeps reading it after it is deleted.
pub const FETCHED_LIMIT: u64 = 1024 * 1024 * 1024;
pub const FETCHED_DAYS: u64 = 3;

/// Trims a cache folder of fetched files (one folder per file inside, by the file's id) to `limit` bytes and
/// `days` days, the oldest first; answers the bytes freed. Off the main thread: it reads the folder.
pub fn trim_fetched(folder: &std::path::Path, limit: u64, days: u64) -> u64 {
    fn size(path: &std::path::Path) -> u64 {
        match std::fs::symlink_metadata(path) {
            Ok(meta) if meta.is_dir() => std::fs::read_dir(path).map(|entries| entries.flatten().map(|entry| size(&entry.path())).sum()).unwrap_or(0),
            Ok(meta) => meta.len(),
            Err(_) => 0,
        }
    }
    let Ok(entries) = std::fs::read_dir(folder) else { return 0 };
    let now = std::time::SystemTime::now();
    let mut kept: Vec<(std::time::SystemTime, u64, std::path::PathBuf)> = entries
        .flatten()
        .map(|entry| {
            let modified = entry.metadata().and_then(|meta| meta.modified()).unwrap_or(now);
            (modified, size(&entry.path()), entry.path())
        })
        .collect();
    kept.sort_by_key(|(modified, _, _)| std::cmp::Reverse(*modified));
    let (mut total, mut freed) = (0u64, 0u64);
    let too_old = std::time::Duration::from_secs(days * 24 * 3600);
    for (modified, bytes, path) in kept {
        let old = now.duration_since(modified).is_ok_and(|age| age > too_old);
        if old || total + bytes > limit {
            let removed = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
            if removed.is_ok() {
                freed += bytes;
            }
        } else {
            total += bytes;
        }
    }
    freed
}

/// What a file is to the player.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Playable {
    Video,
    /// A sound file that is not a voice message (which plays in its bubble).
    Sound,
}

/// Whether a file plays in the app, and as what.
pub fn playable(file: &FileRef) -> Option<Playable> {
    if file.is_video() {
        Some(Playable::Video)
    } else if file.is_audio() {
        Some(Playable::Sound)
    } else {
        None
    }
}

/// Whether a file plays as a voice message, in its bubble: a sound file of a message Talk marks as a voice message
/// (`voice-message`). Every other sound file is a card that opens the player.
pub fn voice_message(message_type: &talk_api::chat::MessageType, file: &FileRef) -> bool {
    *message_type == talk_api::chat::MessageType::VoiceMessage && file.is_audio()
}

/// How a file is played, from the server's first answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Streamed in ranges as it plays.
    Stream,
    /// Fetched whole into [`PLAYING_FOLDER`] first: the file is small, and the server sends no parts or the file is
    /// one read whole better (Ogg).
    FetchFirst,
    /// The server sends no parts, and the file is too large to fetch first.
    TooLarge,
}

/// The way to play a file of `size` bytes in `container` from a server that answers ranges (`ranged`) or not.
///
/// A small Ogg file is fetched first even where the server sends parts: GStreamer's Ogg reader, fed in parts,
/// finds its length by a jump to the end and gets its times wrong after (a 52 second file said 44, from 44).
/// A larger one streams, its sound right and its times perhaps not. (Apple's player opens no Ogg at all.)
pub fn way(ranged: bool, size: Option<u64>, container: Container) -> Way {
    let small = size.is_some_and(|size| size <= FETCH_LIMIT);
    match (ranged, small) {
        (true, true) if container == Container::Ogg => Way::FetchFirst,
        (true, _) => Way::Stream,
        (false, true) => Way::FetchFirst,
        (false, false) => Way::TooLarge,
    }
}

/// A file's container, by its type or else its name: what decides whether a platform's player opens it at all
/// (AVFoundation opens no WebM or Matroska).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    Mp4,
    QuickTime,
    WebM,
    Matroska,
    Ogg,
    /// MP3, WAV, AAC, FLAC and the rest of sound alone.
    Sound,
    Other,
}

impl Container {
    pub fn of(file: &FileRef) -> Self {
        let name = file.name.to_ascii_lowercase();
        let extension = name.rsplit_once('.').map(|(_, extension)| extension).unwrap_or("");
        match (file.mimetype.as_str(), extension) {
            ("video/mp4" | "audio/mp4" | "video/x-m4v", _) | (_, "mp4" | "m4v" | "m4a") => Container::Mp4,
            ("video/quicktime", _) | (_, "mov") => Container::QuickTime,
            ("video/webm" | "audio/webm", _) | (_, "webm") => Container::WebM,
            ("video/x-matroska" | "audio/x-matroska", _) | (_, "mkv" | "mka") => Container::Matroska,
            ("video/ogg" | "audio/ogg", _) | (_, "ogg" | "ogv" | "oga" | "opus") => Container::Ogg,
            (mimetype, _) if mimetype.starts_with("audio/") => Container::Sound,
            _ => Container::Other,
        }
    }

    /// Whether Apple's AVFoundation opens it: MP4 and QuickTime, and sound files but Ogg (its own formats: MP3, AAC,
    /// WAV, AIFF, FLAC, ALAC). WebM, Matroska and Ogg it does not.
    pub fn plays_on_apple(self) -> bool {
        matches!(self, Container::Mp4 | Container::QuickTime | Container::Sound)
    }
}

/// What a file's card says under its name where the platform's player does not open its kind (WebM and Matroska on
/// the Mac, [`Container::plays_on_apple`]), so the person reaches for Open With… before the click.
pub fn plays_elsewhere() -> String {
    // Translators: under a video's name on its card, where this computer's player does not open that kind of video
    // (WebM on the Mac).
    tr("Opens in another app").to_string()
}

/// The type a player is told a file has: the server's (`Content-Type` of its first answer), unless it says nothing
/// more than bytes, then the type Talk gave the file.
pub fn content_type(server: Option<&str>, file: &FileRef) -> String {
    match server.map(str::trim) {
        Some(server) if !server.is_empty() && server != "application/octet-stream" => server.to_string(),
        _ => file.mimetype.clone(),
    }
}

/// Why the player cannot play a file, as a platform's player found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CannotPlay {
    /// Codecs this system lacks, named as the platform's media framework names them ("H.264 (High Profile)
    /// decoder").
    MissingCodecs(Vec<String>),
    /// A container the platform's player does not open at all (WebM or Matroska on the Mac).
    UnsupportedContainer,
    /// The file could not be read from the server, for this kind of failure where it is known; the technical
    /// reason goes to the log.
    Unreadable(Option<crate::failure::Kind>),
    /// The server sends the file only whole, and it is larger than [`FETCH_LIMIT`].
    TooLargeWhole,
    /// Anything else the media framework says (its words go to the log).
    Other,
}

impl CannotPlay {
    /// The player's title for it.
    pub fn title(&self) -> String {
        match self {
            // Translators: the player's title when a codec is missing.
            CannotPlay::MissingCodecs(_) => tr("A Codec Is Missing").to_string(),
            // Translators: the player's title when it cannot play a file.
            _ => tr("Cannot Play").to_string(),
        }
    }

    /// What the player says, in a sentence that says what to do: install the codec, or open the file elsewhere.
    pub fn text(&self) -> String {
        match self {
            CannotPlay::MissingCodecs(codecs) => {
                // Translators: {codecs} names what is missing, as the system's media framework describes it ("H.264
                // (High Profile) decoder").
                fill(tr("This file needs {codecs}, which is not installed on this system. Install it, or open the file in another app."), &[("codecs", &codecs.join(", "))])
            }
            // Translators: the player's message for a video format the system's player does not open (WebM on the
            // Mac).
            CannotPlay::UnsupportedContainer => tr("This kind of video does not play here. Open it in another app.").to_string(),
            CannotPlay::Unreadable(Some(kind)) => crate::failure::plainly(crate::failure::Action::Play, *kind),
            // Translators: the player's message when the file stopped coming from the server while it played.
            CannotPlay::Unreadable(None) => tr("The file could not be read from the server. Try again later.").to_string(),
            // Translators: the player's message when the server sends a large file only whole.
            CannotPlay::TooLargeWhole => tr("This server sends the file only whole, and it is too large to fetch before playing. Save it, or open it in another app.").to_string(),
            // Translators: the player's message for any other reason it cannot play a file.
            CannotPlay::Other => tr("This file cannot be played here. Open it in another app.").to_string(),
        }
    }
}

/// A time as the player shows it: 1:05, or 1:02:05 past an hour.
pub fn clock(time: std::time::Duration) -> String {
    let seconds = time.as_secs();
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn file(name: &str, mimetype: &str) -> FileRef {
        FileRef { name: name.into(), mimetype: mimetype.into(), ..Default::default() }
    }

    #[test]
    fn only_a_voice_message_s_sound_file_plays_in_its_bubble() {
        use talk_api::chat::MessageType;
        assert!(voice_message(&MessageType::VoiceMessage, &file("Talk recording.wav", "audio/wav")));
        assert!(!voice_message(&MessageType::VoiceMessage, &file("cover.png", "image/png")));
        assert!(!voice_message(&MessageType::Comment, &file("song.mp3", "audio/mpeg")));
    }

    #[test]
    fn a_server_that_sends_parts_streams_and_one_that_does_not_fetches_only_small_files() {
        let mp4 = Container::Mp4;
        assert_eq!(way(true, Some(4 * 1024 * 1024 * 1024), mp4), Way::Stream);
        assert_eq!(way(true, Some(1024), mp4), Way::Stream);
        assert_eq!(way(true, None, mp4), Way::Stream);
        assert_eq!(way(false, Some(10 * 1024 * 1024), mp4), Way::FetchFirst);
        assert_eq!(way(false, Some(FETCH_LIMIT), mp4), Way::FetchFirst);
        assert_eq!(way(false, Some(FETCH_LIMIT + 1), mp4), Way::TooLarge);
        assert_eq!(way(false, None, mp4), Way::TooLarge);
        // Ogg read in parts gets its times wrong: a small one is fetched whole, a large one still streams.
        assert_eq!(way(true, Some(400 * 1024), Container::Ogg), Way::FetchFirst);
        assert_eq!(way(true, Some(FETCH_LIMIT + 1), Container::Ogg), Way::Stream);
        assert_eq!(way(true, None, Container::Ogg), Way::Stream);
    }

    #[test]
    fn videos_and_sound_files_play_and_nothing_else() {
        assert_eq!(playable(&file("a.mp4", "video/mp4")), Some(Playable::Video));
        assert_eq!(playable(&file("a.ogg", "audio/ogg")), Some(Playable::Sound));
        assert_eq!(playable(&file("a.pdf", "application/pdf")), None);
        assert_eq!(playable(&file("a.jpg", "image/jpeg")), None);
    }

    #[test]
    fn containers_by_type_or_name_and_what_apple_opens() {
        assert_eq!(Container::of(&file("Clip.MOV", "video/quicktime")), Container::QuickTime);
        assert_eq!(Container::of(&file("clip.mkv", "application/octet-stream")), Container::Matroska);
        assert_eq!(Container::of(&file("clip", "video/webm")), Container::WebM);
        assert_eq!(Container::of(&file("song.mp3", "audio/mpeg")), Container::Sound);
        assert_eq!(Container::of(&file("song.opus", "audio/ogg")), Container::Ogg);
        assert!(Container::Mp4.plays_on_apple() && Container::QuickTime.plays_on_apple() && Container::Sound.plays_on_apple());
        assert!(!Container::WebM.plays_on_apple() && !Container::Matroska.plays_on_apple() && !Container::Ogg.plays_on_apple());
    }

    #[test]
    fn a_missing_codec_is_named_in_words_with_what_to_do() {
        let reason = CannotPlay::MissingCodecs(vec!["H.264 (High Profile) decoder".into()]);
        assert_eq!(reason.title(), "A Codec Is Missing");
        assert!(reason.text().contains("H.264 (High Profile) decoder") && reason.text().contains("another app"), "{}", reason.text());
        assert_eq!(CannotPlay::TooLargeWhole.title(), "Cannot Play");
    }

    #[test]
    fn what_the_player_says_holds_no_technical_words() {
        use crate::failure::Kind;
        assert_eq!(CannotPlay::Unreadable(Some(Kind::Unreachable)).text(), "The server cannot be reached. Try again when the connection is back.");
        assert_eq!(CannotPlay::Unreadable(Some(Kind::NotFound)).text(), "The file is no longer on the server.");
        assert_eq!(CannotPlay::Unreadable(None).text(), "The file could not be read from the server. Try again later.");
        assert_eq!(CannotPlay::Other.text(), "This file cannot be played here. Open it in another app.");
        for reason in [CannotPlay::UnsupportedContainer, CannotPlay::TooLargeWhole, CannotPlay::Unreadable(Some(Kind::Forbidden)), CannotPlay::Unreadable(Some(Kind::ServerError))] {
            let text = reason.text();
            assert!(text.ends_with('.') && !text.contains("error") && !text.contains("http"), "{text}");
        }
    }

    #[test]
    fn the_fetched_files_are_trimmed_newest_kept_first() {
        let folder = std::env::temp_dir().join(format!("vox-trim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        for (index, bytes) in [(1, 600), (2, 300), (3, 300)] {
            let file = folder.join(index.to_string());
            std::fs::create_dir_all(&file).unwrap();
            std::fs::write(file.join("video.mp4"), vec![0u8; bytes]).unwrap();
            // Each newer than the one before (modification times may share a second otherwise).
            let when = std::time::SystemTime::now() - Duration::from_secs(100 - index as u64);
            std::fs::File::options().write(true).open(file.join("video.mp4")).unwrap().set_modified(when).unwrap();
            std::fs::File::open(&file).unwrap().set_modified(when).unwrap();
        }
        assert_eq!(trim_fetched(&folder, 700, 3), 600, "the oldest goes first");
        assert!(folder.join("3").exists() && folder.join("2").exists() && !folder.join("1").exists());
        assert_eq!(trim_fetched(&folder, 700, 0), 600, "anything older than the days goes");
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn the_players_type_is_the_servers_unless_it_says_only_bytes() {
        let clip = file("clip.mov", "video/quicktime");
        assert_eq!(content_type(Some("video/mp4"), &clip), "video/mp4");
        assert_eq!(content_type(Some("application/octet-stream"), &clip), "video/quicktime");
        assert_eq!(content_type(Some(" "), &clip), "video/quicktime");
        assert_eq!(content_type(None, &clip), "video/quicktime");
        assert_eq!(plays_elsewhere(), "Opens in another app");
    }

    #[test]
    fn times_show_hours_only_past_an_hour() {
        assert_eq!(clock(Duration::from_secs(0)), "0:00");
        assert_eq!(clock(Duration::from_secs(65)), "1:05");
        assert_eq!(clock(Duration::from_secs(3725)), "1:02:05");
    }
}
