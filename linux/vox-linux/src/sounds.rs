//! The desktop's sounds by their names in the freedesktop.org sound naming specification (`message-new-instant`,
//! `phone-incoming-call`), found in the sound theme the person chose, else in `freedesktop`'s, as the specification's
//! lookup does: each data folder's `sounds/<theme>/stereo/`, and a name that is not there tried without its last
//! part (`message-new-instant`, then `message-new`, then `message`).
//!
//! Vox Nubis's own ringtones (`vox_core::ringtones::OwnTone`, made in `shared/assets/ringtones/`) are carried in the
//! program and written out as files where first played ([`own_tone`]), as GStreamer plays files.

use std::path::{Path, PathBuf};
use vox_core::ringtones::OwnTone;

/// A new message arrived.
pub const MESSAGE: &str = "message-new-instant";
/// A call is coming in.
pub const INCOMING_CALL: &str = "phone-incoming-call";

/// The file for a sound, in `theme` (the desktop's choice, when known) or the fallback theme.
pub fn find(name: &str, theme: Option<&str>) -> Option<PathBuf> {
    find_in(name, theme, &data_folders())
}

fn find_in(name: &str, theme: Option<&str>, folders: &[PathBuf]) -> Option<PathBuf> {
    let themes: Vec<&str> = theme.into_iter().filter(|theme| *theme != "freedesktop").chain(["freedesktop"]).collect();
    let mut candidate = name;
    loop {
        for theme in &themes {
            for folder in folders {
                for extension in ["oga", "ogg", "wav"] {
                    let path = folder.join("sounds").join(theme).join("stereo").join(format!("{candidate}.{extension}"));
                    if path.is_file() {
                        return Some(path);
                    }
                }
            }
        }
        candidate = &candidate[..candidate.rfind('-')?];
    }
}

/// Each own tone's Ogg Vorbis file, by its identifier.
const OWN_TONES: [(OwnTone, &[u8]); 4] = [
    (OwnTone::Driftwood, include_bytes!("../../../shared/assets/ringtones/driftwood.oga")),
    (OwnTone::Lantern, include_bytes!("../../../shared/assets/ringtones/lantern.oga")),
    (OwnTone::Meadow, include_bytes!("../../../shared/assets/ringtones/meadow.oga")),
    (OwnTone::Landline, include_bytes!("../../../shared/assets/ringtones/landline.oga")),
];

/// The file an own tone plays from, in `folder` (the app's cache), written there from the program the first time or
/// where it differs; `None` where it cannot be written.
pub fn own_tone(tone: OwnTone, folder: &Path) -> Option<PathBuf> {
    let (_, bytes) = OWN_TONES.iter().find(|(own, _)| *own == tone)?;
    let path = folder.join(format!("{}.oga", tone.id()));
    if std::fs::metadata(&path).is_ok_and(|kept| kept.len() == bytes.len() as u64) {
        return Some(path);
    }
    std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&path, bytes)).inspect_err(|error| log::warn!("the ringtone {}: {error}", tone.id())).ok()?;
    Some(path)
}

/// `$XDG_DATA_HOME` (or `~/.local/share`), then `$XDG_DATA_DIRS` (or `/usr/local/share:/usr/share`).
fn data_folders() -> Vec<PathBuf> {
    let home = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".local/share")));
    let shared = std::env::var("XDG_DATA_DIRS").ok().filter(|dirs| !dirs.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    home.into_iter().chain(shared.split(':').filter(|dir| !dir.is_empty()).map(PathBuf::from)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn theme_with(root: &Path, theme: &str, names: &[&str]) {
        let folder = root.join("sounds").join(theme).join("stereo");
        std::fs::create_dir_all(&folder).unwrap();
        for name in names {
            std::fs::write(folder.join(name), b"").unwrap();
        }
    }

    #[test]
    fn the_chosen_theme_first_then_freedesktop_then_shorter_names() {
        let root = std::env::temp_dir().join(format!("vox-sounds-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        theme_with(&root, "freedesktop", &["message-new-instant.oga", "phone.oga"]);
        theme_with(&root, "ocean", &["message-new-instant.ogg"]);
        let folders = [root.clone()];
        assert_eq!(find_in(MESSAGE, Some("ocean"), &folders), Some(root.join("sounds/ocean/stereo/message-new-instant.ogg")));
        assert_eq!(find_in(MESSAGE, None, &folders), Some(root.join("sounds/freedesktop/stereo/message-new-instant.oga")));
        assert_eq!(find_in(INCOMING_CALL, Some("ocean"), &folders), Some(root.join("sounds/freedesktop/stereo/phone.oga")));
        assert_eq!(find_in("bell", None, &folders), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn own_tones_are_written_once_and_again_where_damaged() {
        let folder = tempfile::tempdir().unwrap();
        let ringtones = folder.path().join("ringtones");
        for tone in OwnTone::ALL {
            let path = own_tone(tone, &ringtones).unwrap();
            assert_eq!(path, ringtones.join(format!("{}.oga", tone.id())));
            assert!(std::fs::read(&path).unwrap().starts_with(b"OggS"));
        }
        let lantern = ringtones.join("lantern.oga");
        std::fs::write(&lantern, b"cut short").unwrap();
        own_tone(OwnTone::Lantern, &ringtones).unwrap();
        assert!(std::fs::metadata(&lantern).unwrap().len() > 1_000, "written again");
    }
}
