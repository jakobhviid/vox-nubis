//! Starting at login, in the background (SPEC.md, "Starting at login"): an XDG autostart entry in
//! `~/.config/autostart` that runs the program with `--background`, as Verso's AppImage starts its service. In a
//! Flatpak, which cannot write there, the Background portal makes the entry instead, and gives the leave to run with
//! no window open (SPEC.md, "Running in the background").

use std::path::{Path, PathBuf};
use vox_core::i18n::tr;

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

/// The program's name, as the launcher in front of the window and the Homebrew link carry it.
const PROGRAM: &str = "vox-nubis";

/// What the entry starts, given the running window's path and what is a file: where the window runs from Homebrew's
/// Caskroom, the prefix's `bin/vox-nubis`, as the Caskroom's folder is one version's and goes at the next upgrade;
/// where it runs behind the release tarball's launcher (`libexec/vox-nubis`), that launcher in `bin`, which says why on
/// a system too old for it; otherwise the window itself.
fn to_start(window: &Path, is_file: impl Fn(&Path) -> bool) -> PathBuf {
    let prefix = window.ancestors().find(|folder| folder.file_name().is_some_and(|name| name == "Caskroom")).and_then(Path::parent);
    let install = window.parent().filter(|folder| folder.file_name().is_some_and(|name| name == "libexec")).and_then(Path::parent);
    [prefix, install].into_iter().flatten().map(|folder| folder.join("bin").join(PROGRAM)).find(|launcher| is_file(launcher)).unwrap_or_else(|| window.to_path_buf())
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
    let program = to_start(&std::env::current_exe()?, |path| path.is_file());
    std::fs::create_dir_all(&folder)?;
    let partial = folder.join(format!(".{ENTRY}.partial"));
    std::fs::write(&partial, entry(&program))?;
    std::fs::rename(&partial, &path)
}

/// Starts the app at login, or no longer, in a Flatpak: the Background portal keeps the entry.
pub async fn set_sandboxed(enabled: bool) -> Result<(), String> {
    use ashpd::desktop::background::Background;
    crate::portal::introduce().await;
    let request = Background::request()
        // Translators: why the app asks the system to start it at login; the system shows it in its question (in a
        // Flatpak).
        .reason(tr("Start Vox Nubis at login, for notifications and calls"))
        .auto_start(enabled)
        .command(["vox-nubis", BACKGROUND_ARGUMENT])
        .dbus_activatable(false);
    let answer = request.send().await.map_err(|error| error.to_string())?.response().map_err(|error| error.to_string())?;
    if enabled && !answer.auto_start() {
        // Translators: why Start at Login did not turn on, after "Cannot start at login:".
        return Err(tr("starting at login was not allowed").into());
    }
    Ok(())
}

/// Asks the Background portal, in a Flatpak, to let the app run with no window open: GNOME's portal gives it without
/// asking (Settings, Apps takes it away), lists the app among the background apps in its quick settings, and stops a
/// sandboxed app that runs windowless without leave, at once, so ask before the window hides. The autostart entry is kept as `start_at_login` says. An error when running in the background was
/// refused.
pub async fn request_background(start_at_login: bool) -> Result<(), String> {
    use ashpd::desktop::background::Background;
    crate::portal::introduce().await;
    let request = Background::request()
        // Translators: why the app asks the system to run with no window open; the system shows it in its question
        // (in a Flatpak).
        .reason(tr("Keep notifications and calls coming when the window is closed"))
        .auto_start(start_at_login)
        .command(["vox-nubis", BACKGROUND_ARGUMENT])
        .dbus_activatable(false);
    // Translators: why the app cannot run with its window closed: GNOME's Settings, on its Apps page, has the switch.
    let refused = tr("running in the background is not allowed (Settings, Apps)");
    let answer = request.send().await.map_err(|error| error.to_string())?.response().map_err(|error| match error {
        ashpd::Error::Response(_) => refused.to_string(),
        error => error.to_string(),
    })?;
    if !answer.run_in_background() {
        return Err(refused.into());
    }
    Ok(())
}

/// What GNOME's quick settings say under the app among the background apps, in a Flatpak (the Background portal's
/// `SetStatus`, version 2; nothing where the portal is older).
pub async fn background_status(message: &str) {
    use ashpd::desktop::background::{BackgroundProxy, SetStatusOptions};
    crate::portal::introduce().await;
    if let Ok(proxy) = BackgroundProxy::new().await {
        let _ = proxy.set_status(SetStatusOptions::default().set_message(message)).await;
    }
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
    fn homebrew_starts_the_prefix_link_not_a_version_folder() {
        let window = Path::new("/home/linuxbrew/.linuxbrew/Caskroom/vox-nubis@beta/0.1.0-beta.1/vox-nubis/libexec/vox-nubis");
        let link = Path::new("/home/linuxbrew/.linuxbrew/bin/vox-nubis");
        assert_eq!(to_start(window, |path| path == link), link);
    }

    #[test]
    fn the_tarball_starts_its_launcher_and_a_bare_build_itself() {
        let window = Path::new("/opt/vox-nubis/libexec/vox-nubis");
        let launcher = Path::new("/opt/vox-nubis/bin/vox-nubis");
        assert_eq!(to_start(window, |path| path == launcher), launcher);
        assert_eq!(to_start(window, |_| false), window);
        let built = Path::new("/home/me/vox-nubis/target/release/vox-nubis");
        assert_eq!(to_start(built, |_| true), built);
    }

    #[test]
    fn a_path_with_spaces_or_dollars_is_quoted() {
        assert_eq!(quote("/opt/Vox Nubis/vox-nubis"), "\"/opt/Vox Nubis/vox-nubis\"");
        assert_eq!(quote("/home/$me/bin"), "\"/home/\\$me/bin\"");
    }
}
