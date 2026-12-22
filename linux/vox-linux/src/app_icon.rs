//! The app icon chosen in Preferences, Appearance (`appIcon`; ARCHITECTURE.md, "The app icon's choice"): the cloud on
//! its tile, the default, or the cloud alone. GNOME Shell shows an app's icon from the launcher entry its window's app
//! ID names (`dev.hviid.VoxNubis.desktop`), in the app grid, the dash and the window switcher, so the choice is made in
//! that entry's `Icon` line, as Verso names its looks: the tile by the name every install puts in the icon theme, the
//! cloud by the path of a copy of its drawing in the app's data folder (`Store::icons_folder`), made from the one the
//! install carries among the app's own icons. The window puts the entry right as it starts (an upgrade puts the
//! install's back) and whenever the choice changes. Nothing in a Flatpak, which offers no choice. Adapted from Verso's
//! `verso_linux::app_icon` (THIRD-PARTY-NOTICES.md).

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use vox_core::product::{AppIcon, APP_ID};

use crate::store::Store;

/// The first line of an entry Vox Nubis writes in the user's folder over a system package's own, in
/// `$XDG_DATA_DIRS`: written again from the package's at each start, so it follows the package's changes, and removed
/// while the tile is chosen, or once the package's entry is gone. Its words stay as they are, as they are how Vox
/// Nubis knows the entry for its own.
const WRITTEN: &str = "# Written by Vox Nubis over the installed entry, for the app icon chosen in Preferences (appIcon).\n";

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

/// Name `chosen` in the app's launcher entry, with its drawing copied where it is not the install's own. Nothing in
/// a Flatpak, whose exported entry the sandbox cannot change. Off the window's thread: it reads and writes files.
pub fn apply(store: &Store, chosen: AppIcon) {
    if crate::autostart::sandboxed() {
        return;
    }
    // One at a time: a choice changed as the window starts writes the same files.
    static APPLYING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _applying = APPLYING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let Some(icon) = icon_for(&store.icons_folder(), &icon_folders(), chosen) else { return };
    match name_icon(&application_folders(store), APP_ID, &icon) {
        Ok(_) => {}
        Err(error) => eprintln!("vox-nubis: could not give the launcher entry the app icon {}: {error}", chosen.key()),
    }
}

/// What the entry's `Icon` says for `chosen`: the app's ID for the tile, which every install puts in the icon theme;
/// for the cloud, the path of a copy of its drawing in `copies`, as an install's own folder may be one version's
/// (Homebrew's Caskroom). The copy goes again while the tile is chosen. None where the install has no drawing of it,
/// which leaves the entry as it is.
fn icon_for(copies: &Path, drawings: &[PathBuf], chosen: AppIcon) -> Option<String> {
    if chosen == AppIcon::Tile {
        for other in AppIcon::ALL.into_iter().filter(|icon| *icon != AppIcon::Tile) {
            let _ = std::fs::remove_file(copies.join(format!("{}.svg", other.icon_name())));
        }
        return Some(APP_ID.to_owned());
    }
    let file_name = format!("{}.svg", chosen.icon_name());
    let Some(drawing) = drawings.iter().find_map(|folder| std::fs::read(folder.join(&file_name)).ok()) else {
        eprintln!("vox-nubis: this install has no drawing of the app icon {} ({file_name})", chosen.key());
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
}

/// Name `icon` in the launcher entry `<id>.desktop`, in the first of `folders` (the user's own) or after it. The
/// install's entry in the user's folder (Homebrew's cask, a build of one's own) has its `Icon` line changed and nothing
/// else; over a system package's entry, Vox Nubis writes one of its own in the user's folder while the cloud is
/// chosen. Whether anything changed.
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
    fn the_cloud_is_named_by_its_copy_and_the_tile_by_its_name() {
        let root = tempfile::tempdir().unwrap();
        let copies = root.path().join("icons");
        let drawings = [Path::new(env!("CARGO_MANIFEST_DIR")).join("../packaging/icons")];
        let cloud = icon_for(&copies, &drawings, AppIcon::Cloud).expect("the checkout has the cloud's drawing");
        assert_eq!(PathBuf::from(&cloud), copies.join("dev.hviid.VoxNubis-cloud.svg"));
        assert!(std::fs::read_to_string(&cloud).unwrap().contains("<svg"));
        assert_eq!(icon_for(&copies, &drawings, AppIcon::Tile).as_deref(), Some(APP_ID));
        assert!(!PathBuf::from(&cloud).exists(), "no copy while the tile is chosen");
        assert_eq!(icon_for(&copies, &[root.path().join("nowhere")], AppIcon::Cloud), None, "no drawing: the entry as it is");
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
