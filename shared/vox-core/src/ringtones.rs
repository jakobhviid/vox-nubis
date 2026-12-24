//! Which sound an incoming call rings with (SPEC.md, "Sounds"): the system's own ringtones where the system has them
//! (the Mac's), the desktop's sound theme (Linux's), Vox Nubis's own tones (`shared/assets/ringtones/`, the same on
//! both apps), or one sound file the person imported. The choice is a setting of each platform's
//! (`vox_core::settings::Settings::ringtone`, as a [`Ringtone::key`]), because the system's tones differ; the own
//! tones' identifiers are shared, so a setting synced one day could map them.
//!
//! **Never silent by accident:** a chosen tone that is gone or will not play rings with the platform's fallback
//! ([`resolve`]): the sound theme's ring on Linux, the first own tone on the Mac.
//!
//! **An imported tone** is checked before it is kept ([`check_import`]: it plays, and lasts at most
//! [`MAX_IMPORT_SECONDS`]), then copied into the app's data folder ([`keep_imported`], in [`IMPORTED_FOLDER`], kept
//! through signing out), so it survives the original moving. One at a time: the next replaces it.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::i18n::{fill, to_translate, tr, tr_n};
use crate::settings_rows::Platform;

/// Vox Nubis's own tones, in the apps' order (the first is the Mac's fallback). Their files are
/// `shared/assets/ringtones/<id>.oga` and `.m4a`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OwnTone {
    Driftwood,
    Lantern,
    Meadow,
    Landline,
}

impl OwnTone {
    pub const ALL: [OwnTone; 4] = [OwnTone::Driftwood, OwnTone::Lantern, OwnTone::Meadow, OwnTone::Landline];
    /// What a ring falls back to on the Mac, and its default where the system has no ringtones.
    pub const FALLBACK: OwnTone = OwnTone::Driftwood;

    /// Its identifier, the same on both apps and in its files' names; never changed once released.
    pub fn id(self) -> &'static str {
        match self {
            Self::Driftwood => "driftwood",
            Self::Lantern => "lantern",
            Self::Meadow => "meadow",
            Self::Landline => "landline",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|tone| tone.id() == id)
    }

    /// Its name in English.
    pub fn english(self) -> &'static str {
        match self {
            // Translators: the names of Vox Nubis's own ringtones, in the ringtone's menu: a soft marimba arpeggio.
            Self::Driftwood => to_translate("Driftwood"),
            // Translators: a ringtone's name: a small bell, two notes.
            Self::Lantern => to_translate("Lantern"),
            // Translators: a ringtone's name: a gentle rising chime.
            Self::Meadow => to_translate("Meadow"),
            // Translators: a ringtone's name: an old telephone's double ring.
            Self::Landline => to_translate("Landline"),
        }
    }

    /// Its name, translated.
    pub fn name(self) -> &'static str {
        tr(self.english())
    }
}

/// The Mac's default where the system has it: FaceTime's own default ringtone, as macOS's tone library names its
/// picker's default (`RINGTONE_PICKER_DEFAULT_RINGTONE_NAME`).
pub const MAC_DEFAULT: &str = "Opening";

/// The suffix macOS gives the newer versions of some of its ringtones' files (`Daybreak-EncoreInfinitum.m4r`).
const ENCORE: &str = "-EncoreInfinitum";

/// A ringtone as chosen.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Ringtone {
    /// The platform's default: the sound theme's on Linux; on the Mac, [`MAC_DEFAULT`] where the system has it, else
    /// the first own tone.
    #[default]
    Default,
    /// The desktop's sound theme's ring (`phone-incoming-call`), Linux's.
    SoundTheme,
    /// One of the system's ringtones, by its file's name without the extension (`Opening`,
    /// `Daybreak-EncoreInfinitum`), the Mac's.
    System(String),
    Own(OwnTone),
    /// The sound file the person imported ([`imported`]).
    Imported,
}

impl Ringtone {
    /// Its value in the settings: empty for the default, `theme`, `system:<file name>`, `own:<id>` or `imported`.
    pub fn key(&self) -> String {
        match self {
            Self::Default => String::new(),
            Self::SoundTheme => "theme".into(),
            Self::System(file) => format!("system:{file}"),
            Self::Own(tone) => format!("own:{}", tone.id()),
            Self::Imported => "imported".into(),
        }
    }

    /// From its value in the settings; the default for anything unknown (an own tone of a later version, say).
    pub fn parse(key: &str) -> Self {
        match key {
            "theme" => Self::SoundTheme,
            "imported" => Self::Imported,
            _ => {
                if let Some(file) = key.strip_prefix("system:").filter(|file| !file.is_empty()) {
                    Self::System(file.to_string())
                } else if let Some(tone) = key.strip_prefix("own:").and_then(OwnTone::parse) {
                    Self::Own(tone)
                } else {
                    Self::Default
                }
            }
        }
    }
}

/// What a ring plays: the tone, and whether it is a fallback for a chosen tone that could not be played (to log).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    pub tone: Ringtone,
    pub fell_back: bool,
}

/// The tone a ring plays for the `chosen` one on `platform`, where `playable` says whether a tone can be played
/// here now (its file is there and reads). The default is the platform's ([`Ringtone::Default`]); a tone that cannot
/// be played, or is not the platform's (the sound theme on the Mac, the system's tones on Linux), falls back.
pub fn resolve(chosen: &Ringtone, platform: Platform, playable: impl Fn(&Ringtone) -> bool) -> Resolved {
    let fallback = match platform {
        Platform::Linux => Ringtone::SoundTheme,
        Platform::Mac => Ringtone::Own(OwnTone::FALLBACK),
    };
    let wanted = match (chosen, platform) {
        (Ringtone::Default, Platform::Linux) => Ringtone::SoundTheme,
        (Ringtone::Default, Platform::Mac) => {
            let system = Ringtone::System(MAC_DEFAULT.into());
            return Resolved { tone: if playable(&system) { system } else { fallback }, fell_back: false };
        }
        (Ringtone::SoundTheme, Platform::Mac) | (Ringtone::System(_), Platform::Linux) => return Resolved { tone: fallback, fell_back: true },
        (chosen, _) => chosen.clone(),
    };
    if wanted == fallback || playable(&wanted) {
        Resolved { tone: wanted, fell_back: false }
    } else {
        Resolved { tone: fallback, fell_back: true }
    }
}

/// A system ringtone: its file's name without the extension, and the name shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemTone {
    pub file: String,
    pub name: String,
}

/// The system's ringtones from their files' names (without the extension), named by them without macOS's
/// `-EncoreInfinitum`, in the order of their names (ignoring case). Where two files give one name (`Reflection` and
/// `Reflection-EncoreInfinitum`), the one without the suffix is listed and the other left out.
pub fn system_tones(files: impl IntoIterator<Item = String>) -> Vec<SystemTone> {
    let mut tones: Vec<SystemTone> = Vec::new();
    for file in files {
        let name = file.strip_suffix(ENCORE).unwrap_or(&file).trim().to_string();
        if name.is_empty() {
            continue;
        }
        match tones.iter_mut().find(|tone| tone.name == name) {
            Some(tone) => {
                if !file.ends_with(ENCORE) {
                    tone.file = file;
                }
            }
            None => tones.push(SystemTone { file, name }),
        }
    }
    tones.sort_by_key(|tone| tone.name.to_lowercase());
    tones
}

/// The longest sound file that may be imported as a ringtone.
pub const MAX_IMPORT_SECONDS: u64 = 30;

/// The folder in the app's data folder that holds the imported ringtone; signing out leaves it.
pub const IMPORTED_FOLDER: &str = "ringtone";

/// Why a sound file cannot be a ringtone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ImportRefusal {
    /// It is not a sound file that plays here.
    NotPlayable,
    /// It plays for longer than [`MAX_IMPORT_SECONDS`]: for this many seconds, rounded up.
    TooLong { seconds: u64 },
}

impl ImportRefusal {
    /// What to tell the person, translated, about the file named `name`.
    pub fn message(&self, name: &str) -> String {
        match self {
            // Translators: shown when a file chosen with Choose a Sound… cannot be a ringtone; {name} is the file's name.
            Self::NotPlayable => fill(tr("“{name}” is not a sound file that can be played. Choose another one."), &[("name", &name)]),
            Self::TooLong { seconds } => fill(
                // Translators: shown when a sound chosen as a ringtone is too long; {name} is the file's name, {count}
                // how long it plays, in seconds.
                tr_n(
                    "“{name}” plays for {count} second. A ringtone can be at most 30 seconds long.",
                    "“{name}” plays for {count} seconds. A ringtone can be at most 30 seconds long.",
                    *seconds,
                ),
                &[("name", &name), ("count", seconds)],
            ),
        }
    }
}

/// Whether a sound file that plays for `duration` (`None` where it could not be read as sound) may be a ringtone.
/// Half a second over the limit is let through, for a file cut at 30 seconds whose encoder padded it.
pub fn check_import(duration: Option<Duration>) -> Result<(), ImportRefusal> {
    match duration {
        None => Err(ImportRefusal::NotPlayable),
        Some(duration) if duration.is_zero() => Err(ImportRefusal::NotPlayable),
        Some(duration) if duration > Duration::from_millis(MAX_IMPORT_SECONDS * 1000 + 500) => {
            Err(ImportRefusal::TooLong { seconds: duration.as_secs() + u64::from(duration.subsec_nanos() > 0) })
        }
        Some(_) => Ok(()),
    }
}

/// The imported ringtone in the app's `data` folder, if there is one.
pub fn imported(data: &Path) -> Option<PathBuf> {
    std::fs::read_dir(data.join(IMPORTED_FOLDER))
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| !entry.file_name().to_string_lossy().starts_with('.'))
        .map(|entry| entry.path())
        .find(|path| path.is_file())
}

/// The name an imported ringtone shows by: its file's name without the extension.
pub fn imported_name(path: &Path) -> String {
    path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Keeps a copy of the sound file at `source` as the imported ringtone in the app's `data` folder, in place of the
/// one before; its path. The copy is made under a hidden name first, so a failed copy leaves the one before.
pub fn keep_imported(data: &Path, source: &Path) -> io::Result<PathBuf> {
    let folder = data.join(IMPORTED_FOLDER);
    std::fs::create_dir_all(&folder)?;
    let name = source.file_name().map(|name| safe_name(&name.to_string_lossy())).filter(|name| !name.is_empty()).unwrap_or_else(|| "ringtone".into());
    let incoming = folder.join(".incoming");
    std::fs::copy(source, &incoming).inspect_err(|_| {
        let _ = std::fs::remove_file(&incoming);
    })?;
    for entry in std::fs::read_dir(&folder)?.filter_map(Result::ok) {
        if entry.path() != incoming {
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let kept = folder.join(name);
    std::fs::rename(&incoming, &kept)?;
    Ok(kept)
}

/// Removes the imported ringtone, if there is one.
pub fn remove_imported(data: &Path) -> io::Result<()> {
    match std::fs::remove_dir_all(data.join(IMPORTED_FOLDER)) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        done => done,
    }
}

/// A file's name kept as it is, but for path separators and a leading dot, which would hide it.
fn safe_name(name: &str) -> String {
    let name: String = name.chars().map(|character| if matches!(character, '/' | '\\' | '\0') { '_' } else { character }).collect();
    name.trim_start_matches('.').to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_round_trip_and_unknown_is_the_default() {
        let tones = [
            Ringtone::Default,
            Ringtone::SoundTheme,
            Ringtone::System("Daybreak-EncoreInfinitum".into()),
            Ringtone::System("By The Seaside".into()),
            Ringtone::Own(OwnTone::Landline),
            Ringtone::Imported,
        ];
        for tone in tones {
            assert_eq!(Ringtone::parse(&tone.key()), tone);
        }
        assert_eq!(Ringtone::Default.key(), "");
        assert_eq!(Ringtone::Own(OwnTone::Driftwood).key(), "own:driftwood");
        for unknown in ["own:kazoo", "system:", "loud", "own:"] {
            assert_eq!(Ringtone::parse(unknown), Ringtone::Default, "{unknown}");
        }
    }

    #[test]
    fn own_tones_have_stable_ids_and_names() {
        let ids: Vec<&str> = OwnTone::ALL.iter().map(|tone| tone.id()).collect();
        assert_eq!(ids, ["driftwood", "lantern", "meadow", "landline"]);
        assert_eq!(OwnTone::ALL[0], OwnTone::FALLBACK);
        for tone in OwnTone::ALL {
            assert_eq!(OwnTone::parse(tone.id()), Some(tone));
            assert!(!tone.name().is_empty());
            let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../assets/ringtones");
            assert!(file.join(format!("{}.oga", tone.id())).is_file() && file.join(format!("{}.m4a", tone.id())).is_file(), "{tone:?}'s files");
        }
        assert_eq!(OwnTone::Lantern.name(), "Lantern");
    }

    #[test]
    fn linux_rings_the_sound_theme_unless_another_tone_plays() {
        let all = |_: &Ringtone| true;
        let none = |_: &Ringtone| false;
        let linux = |chosen: Ringtone, playable: &dyn Fn(&Ringtone) -> bool| resolve(&chosen, Platform::Linux, playable);
        assert_eq!(linux(Ringtone::Default, &all), Resolved { tone: Ringtone::SoundTheme, fell_back: false });
        assert_eq!(linux(Ringtone::Own(OwnTone::Meadow), &all).tone, Ringtone::Own(OwnTone::Meadow));
        assert_eq!(linux(Ringtone::Imported, &none), Resolved { tone: Ringtone::SoundTheme, fell_back: true });
        assert_eq!(linux(Ringtone::System("Opening".into()), &all), Resolved { tone: Ringtone::SoundTheme, fell_back: true });
        assert_eq!(linux(Ringtone::SoundTheme, &none), Resolved { tone: Ringtone::SoundTheme, fell_back: false }, "the theme is the last word");
    }

    #[test]
    fn the_mac_rings_opening_by_default_and_falls_back_to_the_first_own_tone() {
        let all = |_: &Ringtone| true;
        let no_system = |tone: &Ringtone| !matches!(tone, Ringtone::System(_));
        let mac = |chosen: Ringtone, playable: &dyn Fn(&Ringtone) -> bool| resolve(&chosen, Platform::Mac, playable);
        assert_eq!(mac(Ringtone::Default, &all), Resolved { tone: Ringtone::System("Opening".into()), fell_back: false });
        assert_eq!(mac(Ringtone::Default, &no_system), Resolved { tone: Ringtone::Own(OwnTone::Driftwood), fell_back: false }, "no tone library: ours");
        assert_eq!(mac(Ringtone::System("Silk".into()), &no_system), Resolved { tone: Ringtone::Own(OwnTone::Driftwood), fell_back: true });
        assert_eq!(mac(Ringtone::Imported, &|tone| *tone != Ringtone::Imported).tone, Ringtone::Own(OwnTone::Driftwood));
        assert_eq!(mac(Ringtone::SoundTheme, &all), Resolved { tone: Ringtone::Own(OwnTone::Driftwood), fell_back: true });
        assert_eq!(mac(Ringtone::Own(OwnTone::Landline), &all).tone, Ringtone::Own(OwnTone::Landline));
    }

    #[test]
    fn system_tones_are_named_by_their_files_without_the_suffix() {
        let files = ["Opening", "Reflection-EncoreInfinitum", "Reflection", "by the way", "Daybreak-EncoreInfinitum", "Apex", "-EncoreInfinitum"];
        let tones = system_tones(files.map(String::from));
        let shown: Vec<(&str, &str)> = tones.iter().map(|tone| (tone.file.as_str(), tone.name.as_str())).collect();
        assert_eq!(shown, [("Apex", "Apex"), ("by the way", "by the way"), ("Daybreak-EncoreInfinitum", "Daybreak"), ("Opening", "Opening"), ("Reflection", "Reflection")]);
        assert!(system_tones(Vec::new()).is_empty());
    }

    #[test]
    fn imports_are_refused_when_silent_or_longer_than_thirty_seconds() {
        assert_eq!(check_import(Some(Duration::from_secs(6))), Ok(()));
        assert_eq!(check_import(Some(Duration::from_millis(30_400))), Ok(()));
        assert_eq!(check_import(Some(Duration::from_millis(31_200))), Err(ImportRefusal::TooLong { seconds: 32 }));
        assert_eq!(check_import(Some(Duration::from_secs(180))), Err(ImportRefusal::TooLong { seconds: 180 }));
        assert_eq!(check_import(None), Err(ImportRefusal::NotPlayable));
        assert_eq!(check_import(Some(Duration::ZERO)), Err(ImportRefusal::NotPlayable));
        assert_eq!(ImportRefusal::TooLong { seconds: 45 }.message("Song.mp3"), "“Song.mp3” plays for 45 seconds. A ringtone can be at most 30 seconds long.");
        assert_eq!(ImportRefusal::NotPlayable.message("notes.txt"), "“notes.txt” is not a sound file that can be played. Choose another one.");
    }

    #[test]
    fn one_imported_tone_is_kept_at_a_time() {
        let root = std::env::temp_dir().join(format!("vox-ringtones-{}", crate::new_reference_id()));
        let data = root.join("data");
        std::fs::create_dir_all(&root).unwrap();
        assert_eq!(imported(&data), None);
        let first = root.join("Bells.m4a");
        std::fs::write(&first, b"first").unwrap();
        let kept = keep_imported(&data, &first).unwrap();
        assert_eq!(kept, data.join("ringtone/Bells.m4a"));
        std::fs::remove_file(&first).unwrap();
        assert_eq!(imported(&data).as_deref(), Some(kept.as_path()), "the copy outlives the original");
        assert_eq!(imported_name(&kept), "Bells");

        let second = root.join(".hidden tune.wav");
        std::fs::write(&second, b"second").unwrap();
        let replaced = keep_imported(&data, &second).unwrap();
        assert_eq!(replaced, data.join("ringtone/hidden tune.wav"));
        assert_eq!(std::fs::read_dir(data.join("ringtone")).unwrap().count(), 1, "the one before is gone");
        assert!(keep_imported(&data, &root.join("missing.mp3")).is_err());
        assert_eq!(imported(&data).as_deref(), Some(replaced.as_path()), "a failed import leaves the one before");

        remove_imported(&data).unwrap();
        assert_eq!(imported(&data), None);
        remove_imported(&data).unwrap();
        let _ = std::fs::remove_dir_all(root);
    }
}
