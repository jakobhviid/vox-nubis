//! Starting at login, in the background (SPEC.md, "Starting at login"): an XDG autostart entry in
//! `~/.config/autostart` that runs the program with `--background`, as Verso's AppImage starts its service. In a
//! Flatpak, which cannot write there, the Background portal makes the entry instead.

use std::path::{Path, PathBuf};

/// The entry's file name, in the autostart folder.
pub const ENTRY: &str = "dev.hviid.VoxNubis.desktop";
/// The argument that starts the app with its window hidden.
pub const BACKGROUND_ARGUMENT: &str = "--background";

/// Whether the app runs in a Flatpak sandbox.
pub fn sandboxed() -> bool {
    Path::new("/.flatpak-info").exists()
}

/// `$XDG_CONFIG_HOME/autostart`, or `~/.config/autostart`.
fn folder() -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty()).map(PathBuf::from);
    config.or_else(|| std::env::var_os("HOME").map(|home| Path::new(&home).join(".config"))).map(|config| config.join("autostart"))
}

/// The entry for a program at `program`.
pub fn entry(program: &Path) -> String {
    format!(
        "[Desktop Entry]\nType=Application\nName=Vox Nubis\nComment=Nextcloud Talk, in the background for notifications and calls\nExec={} {BACKGROUND_ARGUMENT}\nIcon=dev.hviid.VoxNubis\nTerminal=false\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n",
        quote(&program.to_string_lossy())
    )
}

/// A path as the desktop entry specification wants it in `Exec`: quoted when it holds what would split or expand it.
fn quote(path: &str) -> String {
    if path.chars().all(|character| character.is_ascii_alphanumeric() || "/._-+".contains(character)) {
        return path.to_string();
    }
    let mut quoted = String::from("\"");
    for character in path.chars() {
        if matches!(character, '"' | '`' | '$' | '\\') {
            quoted.push('\\');
        }
        quoted.push(character);
    }
    quoted.push('"');
    quoted
}

/// Starts the app at login, or no longer, outside a sandbox: writes the entry for this program (again, so it follows
/// a program that moved) or removes it.
pub fn set(enabled: bool) -> std::io::Result<()> {
    let folder = folder().ok_or_else(|| std::io::Error::other("no home folder"))?;
    let path = folder.join(ENTRY);
    if !enabled {
        return match std::fs::remove_file(&path) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    }
    let program = std::env::current_exe()?;
    std::fs::create_dir_all(&folder)?;
    let partial = folder.join(format!(".{ENTRY}.partial"));
    std::fs::write(&partial, entry(&program))?;
    std::fs::rename(&partial, &path)
}

/// Starts the app at login, or no longer, in a Flatpak: the Background portal keeps the entry.
pub async fn set_sandboxed(enabled: bool) -> Result<(), String> {
    use ashpd::desktop::background::Background;
    let request = Background::request()
        .reason("Start Vox Nubis at login, for notifications and calls")
        .auto_start(enabled)
        .command(["vox-nubis", BACKGROUND_ARGUMENT])
        .dbus_activatable(false);
    let answer = request.send().await.map_err(|error| error.to_string())?.response().map_err(|error| error.to_string())?;
    if enabled && !answer.auto_start() {
        return Err("starting at login was not allowed".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_runs_the_program_in_the_background() {
        let text = entry(Path::new("/usr/bin/vox-nubis"));
        assert!(text.contains("\nExec=/usr/bin/vox-nubis --background\n"));
        assert!(text.contains("\nX-GNOME-Autostart-enabled=true\n"));
    }

    #[test]
    fn a_path_with_spaces_or_dollars_is_quoted() {
        assert_eq!(quote("/opt/Vox Nubis/vox-nubis"), "\"/opt/Vox Nubis/vox-nubis\"");
        assert_eq!(quote("/home/$me/bin"), "\"/home/\\$me/bin\"");
    }
}
