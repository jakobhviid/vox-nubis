//! The app icon chosen in Preferences, Appearance, one for the desktop's light style (`appIcon`) and one for its dark
//! style (`appIconDark`) (ARCHITECTURE.md, "The app icon's choice"), each any of the four drawings. GNOME Shell shows
//! an app's icon from the launcher entry its window's app ID names (`dev.hviid.VoxNubis.desktop`), in the app grid,
//! the dash and the window switcher, so the drawing of the desktop's style now is named in that entry's `Icon` line,
//! as Verso names its looks: the tile by day by the name every install puts in the icon theme, another drawing by the
//! path of a copy in the app's data folder (`Store::icons_folder`), made from the one the install carries among the
//! app's own icons. The window puts the entry right as it starts (an upgrade puts the install's back), whenever the
//! desktop's style turns light or dark, and whenever the choice changes. Nothing in a Flatpak, which offers no choice.
//! Adapted from Verso's `verso_linux::app_icon` (THIRD-PARTY-NOTICES.md).

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use vox_core::product::{AppIcon, APP_ID};

use crate::store::Store;

/// Whether the desktop's style is dark, as the window last heard it: [`apply`] names that style's drawing.
static DARK: AtomicBool = AtomicBool::new(false);

/// Say whether the desktop's style is dark, as the window sees it (libadwaita's style), for the next [`apply`].
pub fn set_dark_style(dark_style: bool) {
    DARK.store(dark_style, Ordering::Relaxed);
}

/// Whether the desktop's style was dark, as last said.
pub fn dark_style() -> bool {
    DARK.load(Ordering::Relaxed)
}

/// The first line of an entry Vox Nubis writes in the user's folder over a system package's own, in
/// `$XDG_DATA_DIRS`: written again from the package's at each start, so it follows the package's changes, and removed
/// while the tile by day is named, or once the package's entry is gone. Its words stay as they are, as they are how Vox
/// Nubis knows the entry for its own.
const WRITTEN: &str = "# Written by Vox Nubis over the installed entry, for the app icon chosen in Preferences (appIcon).\n";

/// The interface's symbolic icons that Adwaita lacks, carried in the program: [`write_embedded_icons`] puts them in a
/// folder the window always finds, whatever the install's layout, under names no icon theme has (`vox-`, or the app's
/// ID) where they are the app's own drawing. The app's symbolic icon is among them for the empty conversation pane,
/// so a program run without an install (the lab's) shows it too, not a missing image.
pub const EMBEDDED_ICONS: &[(&str, &str)] = &[
    ("dev.hviid.VoxNubis-symbolic", include_str!("../../packaging/icons/dev.hviid.VoxNubis-symbolic.svg")),
    ("vox-send-symbolic", include_str!("../../packaging/icons/vox-send-symbolic.svg")),
    ("vox-read-symbolic", include_str!("../../packaging/icons/vox-read-symbolic.svg")),
    ("vox-raise-hand-symbolic", include_str!("../../packaging/icons/vox-raise-hand-symbolic.svg")),
    ("vox-speaker-view-symbolic", include_str!("../../packaging/icons/vox-speaker-view-symbolic.svg")),
    ("vox-chat-symbolic", include_str!("../../packaging/icons/vox-chat-symbolic.svg")),
    ("vox-sidebar-right-symbolic", include_str!("../../packaging/icons/vox-sidebar-right-symbolic.svg")),
    ("vox-camera-off-symbolic", include_str!("../../packaging/icons/vox-camera-off-symbolic.svg")),
    ("vox-microphone-off-symbolic", include_str!("../../packaging/icons/vox-microphone-off-symbolic.svg")),
    ("vox-display-symbolic", include_str!("../../packaging/icons/vox-display-symbolic.svg")),
    ("vox-chat-new-symbolic", include_str!("../../packaging/icons/vox-chat-new-symbolic.svg")),
    ("vox-list-symbolic", include_str!("../../packaging/icons/vox-list-symbolic.svg")),
    ("vox-pin-symbolic", include_str!("../../packaging/icons/vox-pin-symbolic.svg")),
    ("vox-calendar-symbolic", include_str!("../../packaging/icons/vox-calendar-symbolic.svg")),
    ("vox-filter-symbolic", include_str!("../../packaging/icons/vox-filter-symbolic.svg")),
    ("system-users-symbolic", include_str!("../../packaging/icons/system-users-symbolic.svg")),
    ("web-browser-symbolic", include_str!("../../packaging/icons/web-browser-symbolic.svg")),
    ("preferences-system-notifications-symbolic", include_str!("../../packaging/icons/preferences-system-notifications-symbolic.svg")),
    ("preferences-desktop-appearance-symbolic", include_str!("../../packaging/icons/preferences-desktop-appearance-symbolic.svg")),
    ("preferences-system-privacy-symbolic", include_str!("../../packaging/icons/preferences-system-privacy-symbolic.svg")),
];

/// Writes [`EMBEDDED_ICONS`] into `folder`, each file only where it differs, and gives the folder back.
pub fn write_embedded_icons(folder: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(folder)?;
    for (name, svg) in EMBEDDED_ICONS {
        let path = folder.join(format!("{name}.svg"));
        if std::fs::read_to_string(&path).ok().as_deref() != Some(*svg) {
            std::fs::write(&path, svg)?;
        }
    }
    Ok(folder.to_path_buf())
}

/// The folders the app's own icons are in: `share/vox-nubis/icons` beside the installed program (the tarball's
/// `libexec/vox-nubis`, the Flatpak's `/app/bin/vox-nubis`), or, run from a checkout, `linux/packaging/icons`.
pub fn icon_folders() -> Vec<PathBuf> {
    let installed = std::env::current_exe().ok().and_then(|program| Some(program.parent()?.join("../share/vox-nubis/icons")));
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../packaging/icons");
    installed.into_iter().chain([checkout]).filter(|folder| folder.is_dir()).collect()
}

/// The user's folder of launcher entries, then the system's (`$XDG_DATA_DIRS`), the first holding the entry winning.
fn application_folders(store: &Store) -> Vec<PathBuf> {
    let system = std::env::var("XDG_DATA_DIRS").ok().filter(|value| !value.is_empty()).unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    std::iter::once(store.applications_folder()).chain(system.split(':').filter(|folder| !folder.is_empty()).map(|folder| Path::new(folder).join("applications"))).collect()
}

/// Name the drawing chosen for the desktop's style in the app's launcher entry: `appIcon`'s in the light style,
/// `appIconDark`'s in the dark ([`dark_style`]), both read now, with a copy of each kept where it is not the install's
/// own. Nothing in a Flatpak, whose exported entry the sandbox cannot change. Off the window's thread: it reads and
/// writes files.
pub fn apply(store: &Store) {
    if crate::autostart::sandboxed() {
        return;
    }
    // One at a time, each with the choice and the style as they are once it runs: a choice changed, or the style
    // turned, while another writes the same files leaves the entry as the last says.
    static APPLYING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _applying = APPLYING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let settings = store.settings();
    let chosen = [settings.app_icon(false), settings.app_icon(true)];
    let [light, dark] = icons_for(&store.icons_folder(), &icon_folders(), chosen);
    let (look, icon) = if dark_style() { (chosen[1], dark) } else { (chosen[0], light) };
    let Some(icon) = icon else { return };
    if let Err(error) = name_icon(&application_folders(store), APP_ID, &icon) {
        eprintln!("vox-nubis: could not give the launcher entry the app icon {}: {error}", look.key());
    }
}

/// What the entry's `Icon` says for each of `chosen`, the light style's and the dark style's: the app's ID for the
/// tile by day, which every install puts in the icon theme; for another drawing, the path of a copy of it in
/// `copies`, as an install's own folder may be one version's (Homebrew's Caskroom). The copies of both stay, so a
/// change of style needs only the `Icon` line; any other copy goes. None for a drawing the install does not have,
/// which leaves the entry as it is.
fn icons_for(copies: &Path, drawings: &[PathBuf], chosen: [AppIcon; 2]) -> [Option<String>; 2] {
    for other in AppIcon::ALL.into_iter().filter(|icon| *icon != AppIcon::Tile && !chosen.contains(icon)) {
        let _ = std::fs::remove_file(copies.join(format!("{}.svg", other.icon_name())));
    }
    chosen.map(|icon| {
        if icon == AppIcon::Tile {
            return Some(APP_ID.to_owned());
        }
        let file_name = format!("{}.svg", icon.icon_name());
        let Some(drawing) = drawings.iter().find_map(|folder| std::fs::read(folder.join(&file_name)).ok()) else {
            eprintln!("vox-nubis: this install has no drawing of the app icon {} ({file_name})", icon.key());
            return None;
        };
        let copy = copies.join(&file_name);
        // Private, as the app's other folders are (`Store`).
        use std::os::unix::fs::DirBuilderExt;
        let made = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(copies);
        if let Err(error) = made.and_then(|()| replace_if_changed(&copy, &drawing)) {
            eprintln!("vox-nubis: could not keep the app icon in {}: {error}", copies.display());
            return None;
        }
        copy.to_str().map(str::to_owned)
    })
}

/// Name `icon` in the launcher entry `<id>.desktop`, in the first of `folders` (the user's own) or after it. The
/// install's entry in the user's folder (Homebrew's cask, a build of one's own) has its `Icon` line changed and nothing
/// else; over a system package's entry, Vox Nubis writes one of its own in the user's folder while it names another
/// drawing than the tile by day. Whether anything changed.
fn name_icon(folders: &[PathBuf], id: &str, icon: &str) -> std::io::Result<bool> {
    let Some((own_folder, others)) = folders.split_first() else { return Ok(false) };
    let file_name = format!("{id}.desktop");
    let own = own_folder.join(&file_name);
    // A link is the user's own arrangement, and what it points at may be anyone's: left alone.
    if own.is_symlink() {
        return Ok(false);
    }
    match std::fs::read(&own) {
        Ok(bytes) => {
            let Ok(text) = String::from_utf8(bytes) else { return Ok(false) };
            if !text.starts_with(WRITTEN) {
                return replace_if_changed(&own, with_icon(&text, icon).as_bytes());
            }
        }
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error),
        Err(_) => {}
    }
    let installed = others.iter().find_map(|folder| std::fs::read_to_string(folder.join(&file_name)).ok());
    match installed {
        Some(text) if icon != id => replace_if_changed(&own, format!("{WRITTEN}{}", with_icon(&text, icon)).as_bytes()),
        // Vox Nubis's own entry, if any, goes: the package's shows its own icon.
        _ => match std::fs::remove_file(&own) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        },
    }
}

/// The entry's text with the `Icon` line of its `[Desktop Entry]` group saying `icon`, added under the group's heading
/// where it has none; every other line as it was.
fn with_icon(text: &str, icon: &str) -> String {
    // A value's backslash is written doubled (the Desktop Entry Specification's escapes).
    let line = format!("Icon={}", icon.replace('\\', "\\\\"));
    let mut group = "";
    let mut named = false;
    let mut lines: Vec<String> = Vec::new();
    for current in text.lines() {
        if current.starts_with('[') {
            group = current.trim();
        }
        if group == "[Desktop Entry]" && !named && current.starts_with("Icon=") {
            lines.push(line.clone());
            named = true;
        } else {
            lines.push(current.to_owned());
        }
    }
    if !named {
        if let Some(heading) = lines.iter().position(|current| current.trim() == "[Desktop Entry]") {
            lines.insert(heading + 1, line);
        }
    }
    lines.join("\n") + "\n"
}

/// Write `contents` to `path` unless it holds them already: through a file beside it, renamed into place, so the file
/// is never missing or half written. Homebrew moves its own entry back at an upgrade, and the upgrade fails where it is
/// gone. Whether it was written.
fn replace_if_changed(path: &Path, contents: &[u8]) -> std::io::Result<bool> {
    if std::fs::read(path).ok().as_deref() == Some(contents) {
        return Ok(false);
    }
    let folder = path.parent().ok_or_else(|| std::io::Error::from(ErrorKind::InvalidInput))?;
    std::fs::create_dir_all(folder)?;
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    // Hidden, and not named `.desktop`, so nothing reads it as an entry meanwhile.
    let temporary = folder.join(format!(".{name}.{}.vox-nubis", std::process::id()));
    std::fs::write(&temporary, contents)?;
    std::fs::rename(&temporary, path)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ENTRY: &str = "[Desktop Entry]\nName=Vox Nubis\nExec=/home/linuxbrew/.linuxbrew/bin/vox-nubis\nIcon=dev.hviid.VoxNubis\n\
                         Terminal=false\nType=Application\n";

    fn folders(root: &Path) -> Vec<PathBuf> {
        vec![root.join("home/applications"), root.join("system/applications")]
    }

    fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn only_the_icon_line_of_the_entry_changes() {
        let cloud = with_icon(ENTRY, "/home/me/.local/share/vox-nubis/icons/dev.hviid.VoxNubis-cloud.svg");
        assert_eq!(cloud, ENTRY.replace("Icon=dev.hviid.VoxNubis\n", "Icon=/home/me/.local/share/vox-nubis/icons/dev.hviid.VoxNubis-cloud.svg\n"));
        assert_eq!(with_icon(&cloud, APP_ID), ENTRY, "back at the tile, the entry is as it was");
        let action = format!("{ENTRY}\n[Desktop Action new]\nName=New\nIcon=document-new\n");
        assert!(with_icon(&action, "x").ends_with("Icon=document-new\n"), "an action's icon is its own");
        assert_eq!(with_icon("[Desktop Entry]\nName=Vox Nubis\n", "x"), "[Desktop Entry]\nIcon=x\nName=Vox Nubis\n");
    }

    #[test]
    fn the_users_own_entry_is_changed_in_place_and_kept() {
        let root = tempfile::tempdir().unwrap();
        let folders = folders(root.path());
        let own = folders[0].join("dev.hviid.VoxNubis.desktop");
        write(&own, ENTRY);
        assert!(name_icon(&folders, APP_ID, "/icons/dev.hviid.VoxNubis-cloud.svg").unwrap());
        assert!(std::fs::read_to_string(&own).unwrap().contains("\nIcon=/icons/dev.hviid.VoxNubis-cloud.svg\n"));
        assert!(!name_icon(&folders, APP_ID, "/icons/dev.hviid.VoxNubis-cloud.svg").unwrap(), "already so");
        assert!(name_icon(&folders, APP_ID, APP_ID).unwrap());
        assert_eq!(std::fs::read_to_string(&own).unwrap(), ENTRY, "back at the tile, Homebrew's entry as it installed it");
        let left: Vec<_> = std::fs::read_dir(&folders[0]).unwrap().flatten().map(|entry| entry.file_name()).collect();
        assert_eq!(left, ["dev.hviid.VoxNubis.desktop"], "no file of its own left beside it");
    }

    #[test]
    fn over_a_packages_entry_vox_nubis_writes_its_own_while_the_cloud_is_chosen() {
        let root = tempfile::tempdir().unwrap();
        let folders = folders(root.path());
        let own = folders[0].join("dev.hviid.VoxNubis.desktop");
        assert!(!name_icon(&folders, APP_ID, "/icons/cloud.svg").unwrap(), "no entry anywhere: nothing");
        write(&folders[1].join("dev.hviid.VoxNubis.desktop"), ENTRY);
        assert!(!name_icon(&folders, APP_ID, APP_ID).unwrap(), "the tile: the package's as it is");
        assert!(!own.exists());
        assert!(name_icon(&folders, APP_ID, "/icons/cloud.svg").unwrap());
        let written = std::fs::read_to_string(&own).unwrap();
        assert!(written.starts_with(WRITTEN) && written.contains("\nIcon=/icons/cloud.svg\n"));
        assert!(name_icon(&folders, APP_ID, APP_ID).unwrap());
        assert!(!own.exists(), "the tile again: the package's own shows");
        assert!(name_icon(&folders, APP_ID, "/icons/cloud.svg").unwrap());
        std::fs::remove_file(folders[1].join("dev.hviid.VoxNubis.desktop")).unwrap();
        assert!(name_icon(&folders, APP_ID, "/icons/cloud.svg").unwrap());
        assert!(!own.exists(), "the package's entry is gone, so Vox Nubis's goes with it");
    }

    #[test]
    fn a_drawing_is_named_by_its_copy_and_the_tile_by_day_by_its_name() {
        let root = tempfile::tempdir().unwrap();
        let copies = root.path().join("icons");
        let drawings = [Path::new(env!("CARGO_MANIFEST_DIR")).join("../packaging/icons")];
        let [cloud, cloud_night] = icons_for(&copies, &drawings, [AppIcon::Cloud, AppIcon::CloudNight]).map(|icon| icon.expect("the checkout has the drawings"));
        assert_eq!(PathBuf::from(&cloud), copies.join("dev.hviid.VoxNubis-cloud.svg"));
        assert_eq!(PathBuf::from(&cloud_night), copies.join("dev.hviid.VoxNubis-cloud-night.svg"));
        assert!(std::fs::read_to_string(&cloud).unwrap().contains("<svg"));
        let [tile, tile_night] = icons_for(&copies, &drawings, [AppIcon::Tile, AppIcon::TileNight]);
        assert_eq!(tile.as_deref(), Some(APP_ID));
        assert_eq!(tile_night.map(PathBuf::from), Some(copies.join("dev.hviid.VoxNubis-night.svg")));
        assert!(!PathBuf::from(&cloud).exists() && !PathBuf::from(&cloud_night).exists(), "only the copies of the drawings chosen stay");
        let [missing, _] = icons_for(&copies, &[root.path().join("nowhere")], [AppIcon::Cloud, AppIcon::Tile]);
        assert_eq!(missing, None, "no drawing: the entry as it is");
    }

    #[test]
    fn the_entry_names_the_drawing_of_the_style() {
        let root = tempfile::tempdir().unwrap();
        let store = Store::at(root.path());
        let entry = store.applications_folder().join("dev.hviid.VoxNubis.desktop");
        write(&entry, ENTRY);
        let mut settings = store.settings();
        settings.app_icon = AppIcon::Cloud.key().into();
        store.save_settings(&settings).unwrap();
        let icon_line = || std::fs::read_to_string(&entry).unwrap().lines().find(|line| line.starts_with("Icon=")).unwrap().to_owned();
        set_dark_style(true);
        apply(&store);
        assert!(icon_line().ends_with("/dev.hviid.VoxNubis-night.svg"), "dark: the tile by night, the default");
        set_dark_style(false);
        apply(&store);
        assert!(icon_line().ends_with("/dev.hviid.VoxNubis-cloud.svg"), "light: the cloud chosen");
        settings.app_icon = AppIcon::Tile.key().into();
        store.save_settings(&settings).unwrap();
        apply(&store);
        assert_eq!(std::fs::read_to_string(&entry).unwrap(), ENTRY, "the tile by day: the entry as installed");
    }

    #[test]
    fn every_icon_of_the_apps_own_is_carried_outlined_and_packaged() {
        let linux = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let carried: Vec<&str> = EMBEDDED_ICONS.iter().map(|(name, _)| *name).collect();
        // Every `vox-` icon the window names is carried, as no theme has it.
        for source in std::fs::read_dir(linux.join("vox-nubis/src")).unwrap().flatten() {
            let text = std::fs::read_to_string(source.path()).unwrap_or_default();
            for name in text.split('"').filter(|part| part.starts_with("vox-") && part.ends_with("-symbolic")) {
                assert!(carried.contains(&name), "{name}, named in {}, is not in EMBEDDED_ICONS", source.path().display());
            }
        }
        let tarball = std::fs::read_to_string(linux.join("packaging/vox-nubis-tarball.sh")).unwrap();
        let flatpak = std::fs::read_to_string(linux.join("packaging/flatpak/dev.hviid.VoxNubis.yml")).unwrap();
        for (name, svg) in EMBEDDED_ICONS {
            // GTK before 4.20 colours a symbolic icon's fills only: a stroke would draw filled.
            assert!(!svg.contains("stroke=") && !svg.contains("stroke:"), "{name} has a stroke");
            if name.starts_with("vox-") {
                assert!(tarball.contains(name) && flatpak.contains(&format!("icons/{name}.svg")), "{name} is not in the tarball or the Flatpak");
            }
        }
    }

    #[test]
    fn every_choice_is_drawn() {
        let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../packaging/icons");
        for icon in AppIcon::ALL {
            let drawing = checkout.join(format!("{}.svg", icon.icon_name()));
            assert!(drawing.is_file(), "{}: {} is missing", icon.key(), drawing.display());
        }
    }
}
