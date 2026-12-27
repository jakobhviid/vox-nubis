//! Restarting as the newer version once an update is installed (ARCHITECTURE.md, "Restarting for an update"; the rules
//! are the core's, `vox_core::update_restart`). Homebrew's cask replaces the files while the old version runs on, and
//! its postflight runs the new `vox-nubis --restart-for-update`, which asks a running Vox Nubis over D-Bus to restart:
//! the app's action `restart-for-update`, with the program to start, the prefix's `bin/vox-nubis`, which is the new
//! version's now. The running app restarts at once, or after the call; it starts that program with `--replacing` and
//! its own process id, and `--background` where its window was hidden (in a systemd scope of its own where systemd
//! runs, as a service's processes end with it), then quits as its Quit does. The new one waits
//! for the old to end before it takes the app's name on the bus, or it would only hand its start to the old one.
//!
//! A running version from before this (2.0.0-beta.2 and earlier) has no such action, and cannot say whether its window
//! is shown. How it was started says the most: the process that owns the app's name on the bus, its command line,
//! with `--background` (a login) or `--search-provider` (the desktop's search) for one started hidden. It is quit with
//! its own Quit action, and the new one started by the bus (D-Bus activation, the service file the cask installs,
//! which starts it hidden for searches and runs on where Run in Background is on), its window then opened unless the
//! old one was started hidden. Where the command line cannot be read, the window opens: an extra window does less harm
//! than one that seems to have quit. Not running, nothing is started.
//!
//! Homebrew runs the postflight in its sandbox, with its own empty home and its environment's names prefixed with
//! `HOMEBREW_`, so the session's bus is found from those, else at `/run/user/UID/bus`; processes started from there
//! would stay in the sandbox, which is why the running app, or the bus, starts the new one.
//!
//! **In a Flatpak** nothing runs after an update, and the app cannot see its installation, so it asks the Flatpak
//! portal (`org.freedesktop.portal.Flatpak`) for an update monitor at its start (`watch_flatpak_updates`). The portal
//! says `UpdateAvailable` with the running, installed and remote commits; an installed commit other than the running
//! one is an update installed (by the software centre, `flatpak update`), and asks the same rule as the cask's step
//! does. A remote commit alone is an update not installed yet, which the app leaves to the software centre. The new
//! version starts through the portal's `Spawn` with its `latest-version` flag, in a sandbox of its own (not the old
//! one's, which would run the old files), with `--replacing-app` (and `--background` where the window was hidden): its
//! process ids are not this sandbox's, so it waits for the app's name on the bus to have no owner rather than for a
//! process id. The portal keeps no tie to it (no `watch-bus` flag), so it runs on as this one quits.

use crate::window::Window;
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};
use vox_core::i18n::tr;
use vox_core::product;
use vox_core::update_restart::{Answer, Mode, UpdateRestart};

/// The app's action, on the bus as `org.gtk.Actions` at the app's object path.
pub const ACTION: &str = "restart-for-update";
/// The action's state: what it answered, for `--restart-for-update` to say.
const WAITING: &str = "after-the-call";
const RESTARTING: &str = "restarting";
/// How long the new version waits for the old to end: quitting takes two seconds at most (`window::QUIT_DEADLINE`),
/// and a camera stopping two more.
const REPLACING_WAIT: Duration = Duration::from_secs(30);

/// What starts the new version.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
    /// This program, the new version's (Homebrew's `bin/vox-nubis`).
    Program(String),
    /// The Flatpak portal's `Spawn`, the installed version in a new sandbox.
    Flatpak,
}

struct State {
    window: Weak<Window>,
    rule: UpdateRestart,
    target: Option<Target>,
    /// The Flatpak portal's update monitor's signal, while the app runs.
    monitor: Option<gio::SignalSubscription>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State { window: Weak::new(), rule: UpdateRestart::new(), target: None, monitor: None });
}

/// The Flatpak portal, on the session bus.
const PORTAL: &str = "org.freedesktop.portal.Flatpak";
const PORTAL_PATH: &str = "/org/freedesktop/portal/Flatpak";
const MONITOR: &str = "org.freedesktop.portal.Flatpak.UpdateMonitor";
/// `Spawn`'s flag for the latest installed version of the app, rather than the running one's commit.
const SPAWN_LATEST_VERSION: u32 = 2;
/// The Flatpak's command (`command:` in `linux/packaging/flatpak/dev.hviid.VoxNubis.yml`).
const FLATPAK_COMMAND: &str = "vox-nubis";

/// The action, on the app from its start (`main`'s startup), so the bus has it as soon as the app has its name.
pub fn install(app: &gtk::Application) {
    let action = gio::SimpleAction::new_stateful(ACTION, Some(glib::VariantTy::STRING), &"".to_variant());
    action.connect_activate(|action, parameter| {
        let Some(program) = parameter.and_then(|parameter| parameter.get::<String>()).filter(|program| !program.is_empty()) else { return };
        let answer = asked(Target::Program(program));
        action.set_state(&match answer {
            Some(Answer::AfterTheCall) => WAITING,
            _ => RESTARTING,
        }.to_variant());
    });
    app.add_action(&action);
}

/// The window, once made: whether a call is going and whether the window is shown.
pub fn attach(window: &Rc<Window>) {
    STATE.with(|state| state.borrow_mut().window = Rc::downgrade(window));
}

fn asked(target: Target) -> Option<Answer> {
    let window = STATE.with(|state| state.borrow().window.upgrade());
    let (in_call, shown) = window.as_ref().map_or((false, false), |window| (window.in_any_call(), window.window.is_visible()));
    let answer = STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.target = Some(target.clone());
        state.rule.asked(in_call, shown)
    });
    log::info!("asked to restart for an update as {target:?}: {answer:?}");
    if let Answer::Now(mode) = answer {
        restart(&target, mode);
    }
    Some(answer)
}

/// In a Flatpak (`/.flatpak-info`), from the app's start: the portal's update monitor, whose `UpdateAvailable` with an
/// installed commit other than the running one asks for a restart, as the cask's step does. Outside a Flatpak, or
/// where the portal has no monitor (before Flatpak 1.5), nothing.
pub fn watch_flatpak_updates(app: &gtk::Application) {
    if !std::path::Path::new("/.flatpak-info").exists() {
        return;
    }
    let Some(bus) = app.dbus_connection() else { return };
    let options = glib::VariantDict::new(None).end();
    bus.call(Some(PORTAL), PORTAL_PATH, PORTAL, "CreateUpdateMonitor", Some(&glib::Variant::tuple_from_iter([options])), Some(glib::VariantTy::new("(o)").expect("a type")), gio::DBusCallFlags::NONE, -1, gio::Cancellable::NONE, glib::clone!(
        #[strong]
        bus,
        move |answer| {
            let path = match answer.map(|reply| reply.child_value(0).str().map(str::to_owned)) {
                Ok(Some(path)) => path,
                Ok(None) => return,
                Err(error) => {
                    log::warn!("no Flatpak update monitor, so no restart after an update: {error}");
                    return;
                }
            };
            log::info!("watching for Flatpak updates at {path}");
            let subscription = bus.subscribe_to_signal(Some(PORTAL), Some(MONITOR), Some("UpdateAvailable"), Some(&path), None, gio::DBusSignalFlags::NONE, |signal| {
                let Some(info) = signal.parameters.try_child_value(0).map(|info| glib::VariantDict::new(Some(&info))) else { return };
                let commit = |key: &str| info.lookup_value(key, Some(glib::VariantTy::STRING)).and_then(|value| value.get::<String>());
                let (running, local) = (commit("running-commit"), commit("local-commit"));
                log::info!("the Flatpak portal says an update is available: running {running:?}, installed {local:?}, remote {:?}", commit("remote-commit"));
                if installed_update(running.as_deref(), local.as_deref()) {
                    asked(Target::Flatpak);
                }
            });
            STATE.with(|state| state.borrow_mut().monitor = Some(subscription));
        }
    ));
}

/// Whether the portal's commits say a newer version is installed: the installed commit is known and is not the
/// running one. A remote commit alone is an update not installed yet.
fn installed_update(running: Option<&str>, local: Option<&str>) -> bool {
    match (running, local) {
        (Some(running), Some(local)) => !local.is_empty() && local != running,
        _ => false,
    }
}

/// A call started, changed or ended (`Window::refresh_call_buttons`): a restart that waited for it goes now.
pub fn call_changed(window: &Window) {
    let waiting = STATE.with(|state| state.borrow().rule.is_waiting());
    if !waiting {
        return;
    }
    let (in_call, shown) = (window.in_any_call(), window.window.is_visible());
    let (mode, target) = STATE.with(|state| {
        let mut state = state.borrow_mut();
        (state.rule.call_changed(in_call, shown), state.target.clone())
    });
    if let (Some(mode), Some(target)) = (mode, target) {
        log::info!("the call ended: restarting for the update, {mode:?}");
        // After the call's own leave has been handed off, on the next turn of the loop.
        glib::idle_add_local_once(move || restart(&target, mode));
    }
}

/// Starts the new version to replace this process, in `mode`, and quits as Quit does. Where it cannot be started, the
/// app runs on, as the old version, and says so on stderr (the journal, where the session keeps it).
fn restart(target: &Target, mode: Mode) {
    match target {
        Target::Program(program) => restart_program(program, mode),
        Target::Flatpak => restart_flatpak(mode),
    }
}

/// The Flatpak's restart: the portal's `Spawn` of the installed version, in a new sandbox, then Quit once it answers.
fn restart_flatpak(mode: Mode) {
    let Some(bus) = gio::Application::default().and_then(|app| app.dbus_connection()) else { return };
    let home = glib::home_dir();
    bus.call(Some(PORTAL), PORTAL_PATH, PORTAL, "Spawn", Some(&spawn_args(&home.to_string_lossy(), mode)), Some(glib::VariantTy::new("(u)").expect("a type")), gio::DBusCallFlags::NONE, -1, gio::Cancellable::NONE, move |answer| {
        match answer.map(|reply| reply.child_value(0).get::<u32>()) {
            Ok(pid) => {
                log::info!("restarting as the new version through the Flatpak portal ({pid:?}), {mode:?}");
                if let Some(app) = gio::Application::default() {
                    app.quit();
                }
            }
            Err(error) => log::warn!("the Flatpak portal did not start the new version: {error}; running on"),
        }
    });
}

/// `Spawn`'s `(ayaaya{uh}a{ss}ua{sv})`: `vox-nubis --replacing-app` (with `--background` in that mode) run from
/// `directory`, the latest installed version, with no files passed, no environment beyond the sandbox's own and no
/// options. Paths and arguments are bytestrings with their closing nul, as the portal reads them.
fn spawn_args(directory: &str, mode: Mode) -> glib::Variant {
    let bytes = |text: &str| {
        let mut bytes = text.as_bytes().to_vec();
        bytes.push(0);
        glib::Variant::array_from_fixed_array(&bytes)
    };
    let mut arguments = vec![FLATPAK_COMMAND, "--replacing-app"];
    if mode == Mode::Background {
        arguments.push("--background");
    }
    glib::Variant::tuple_from_iter([
        bytes(directory),
        glib::Variant::array_from_iter_with_type(glib::VariantTy::BYTE_STRING, arguments.into_iter().map(bytes)),
        glib::Variant::array_from_iter_with_type(glib::VariantTy::new("{uh}").expect("a type"), std::iter::empty::<glib::Variant>()),
        std::collections::HashMap::<String, String>::new().to_variant(),
        SPAWN_LATEST_VERSION.to_variant(),
        glib::VariantDict::new(None).end(),
    ])
}

/// Starts `program` to replace this process, in `mode`, and quits as Quit does.
///
/// Under systemd it starts in a scope of its own (`systemd-run --user --scope`): started by the bus or at login, the
/// app is a systemd service, and the service's processes all end with it, a child in a session of its own too.
fn restart_program(program: &str, mode: Mode) {
    let mut arguments = Vec::new();
    if mode == Mode::Background {
        arguments.push("--background".to_string());
    }
    arguments.extend(["--replacing".to_string(), std::process::id().to_string()]);
    let started = if std::path::Path::new("/run/systemd/system").is_dir() { in_own_scope(program, &arguments) } else { None };
    let started = started.or_else(|| match spawn(std::process::Command::new(program).args(&arguments)) {
        Ok(child) => Some(child.id()),
        Err(error) => {
            log::warn!("could not start the new version, {program}: {error}; running on");
            None
        }
    });
    if let Some(pid) = started {
        log::info!("restarting as the new version, {program} ({pid}), {mode:?}");
        if let Some(app) = gio::Application::default() {
            app.quit();
        }
    }
}

/// `program` started through `systemd-run --user --scope`, once it is out of this process's control group: its id, or
/// none where systemd-run is missing or failed, for a plain start instead.
fn in_own_scope(program: &str, arguments: &[String]) -> Option<u32> {
    let unit = format!("app-{}-update{}.scope", product::APP_ID, glib::real_time());
    let mut command = std::process::Command::new("systemd-run");
    command.args(["--user", "--scope", "--collect", "--quiet", "--unit", &unit, "--", program]).args(arguments);
    let mut child = spawn(&mut command).ok()?;
    let own = std::fs::read_to_string("/proc/self/cgroup").ok()?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if !matches!(child.try_wait(), Ok(None)) {
            log::warn!("systemd-run did not start the new version");
            return None;
        }
        if std::fs::read_to_string(format!("/proc/{}/cgroup", child.id())).is_ok_and(|group| !group.is_empty() && group != own) {
            return Some(child.id());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    // Still starting: a plain start would make two.
    log::warn!("systemd-run is slow to start the new version; quitting anyway");
    Some(child.id())
}

/// Spawns `command` in a session of its own, so it does not end with this process's.
fn spawn(command: &mut std::process::Command) -> std::io::Result<std::process::Child> {
    use std::os::unix::process::CommandExt;
    command.stdin(std::process::Stdio::null());
    // SAFETY: `setsid` is async-signal-safe and touches no memory of the parent's.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    command.spawn()
}

/// `--replacing PID`: started by the version it replaces, waits for that process to end before going on.
pub fn wait_for(pid: i32) {
    let deadline = Instant::now() + REPLACING_WAIT;
    while Instant::now() < deadline && std::path::Path::new(&format!("/proc/{pid}")).exists() {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// `--replacing-app`: started through the Flatpak portal by the version it replaces, whose process ids this sandbox
/// does not see, waits for the app's name on the session bus to have no owner (the old version gone) before going on.
pub fn wait_for_app() {
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else { return };
    let deadline = Instant::now() + REPLACING_WAIT;
    while Instant::now() < deadline && has_owner(&bus) {
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// `--restart-for-update`, the cask's postflight: asks a running Vox Nubis to restart as `program` (the new version),
/// says what happened, and ends. Not running, it says nothing. Always succeeds, so a failure here never fails the
/// install.
pub fn ask_running(program: &str) -> glib::ExitCode {
    let Some(bus) = session_bus() else { return glib::ExitCode::SUCCESS };
    if !has_owner(&bus) {
        return glib::ExitCode::SUCCESS;
    }
    let path = object_path();
    // Read before anything is asked, while the old version runs.
    let started_with = owner_arguments(&bus);
    // The app's actions by name: `Describe` answers for one the app does not have too.
    let has_action = bus
        .call_sync(Some(product::APP_ID), &path, "org.gtk.Actions", "List", None, None, gio::DBusCallFlags::NONE, 5000, gio::Cancellable::NONE)
        .ok()
        .and_then(|reply| reply.child_value(0).get::<Vec<String>>())
        .is_some_and(|names| names.iter().any(|name| name == ACTION));
    if has_action {
        let activated = bus.call_sync(
            Some(product::APP_ID),
            &path,
            "org.gtk.Actions",
            "Activate",
            Some(&activate_args(ACTION, Some(program.to_variant()))),
            None,
            gio::DBusCallFlags::NONE,
            5000,
            gio::Cancellable::NONE,
        );
        if let Err(error) = activated {
            // Translators: Said by `vox-nubis --restart-for-update` in Homebrew's output after an update, then the error.
            eprintln!("{}: {error}", tr("Vox Nubis could not be asked to restart"));
            return glib::ExitCode::SUCCESS;
        }
        let state = bus
            .call_sync(Some(product::APP_ID), &path, "org.gtk.Actions", "Describe", Some(&(ACTION,).to_variant()), None, gio::DBusCallFlags::NONE, 5000, gio::Cancellable::NONE)
            .ok()
            .and_then(|reply| reply.child_value(0).child_value(2).iter().next())
            .and_then(|state| state.as_variant().unwrap_or(state).get::<String>());
        if state.as_deref() == Some(WAITING) {
            // Translators: Homebrew's output after an update, while the running app is in a call.
            println!("{}", tr("Vox Nubis restarts as the new version once the call ends."));
        } else {
            // Translators: Homebrew's output after an update, the running app restarting.
            println!("{}", tr("Vox Nubis is restarting as the new version."));
        }
        return glib::ExitCode::SUCCESS;
    }
    // A version from before the action: its Quit, then the bus starts the new one.
    let quit = bus.call_sync(Some(product::APP_ID), &path, "org.gtk.Actions", "Activate", Some(&activate_args("quit", None)), None, gio::DBusCallFlags::NONE, 5000, gio::Cancellable::NONE);
    if let Err(error) = quit {
        eprintln!("{}: {error}", tr("Vox Nubis could not be asked to restart"));
        return glib::ExitCode::SUCCESS;
    }
    let deadline = Instant::now() + Duration::from_secs(15);
    while has_owner(&bus) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(200));
    }
    // The bus reads its service files again first: dbus-broker does not watch the folder, so the file Homebrew put
    // there after the session began is unknown to it until asked.
    let _ = bus.call_sync(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", "org.freedesktop.DBus", "ReloadConfig", None, None, gio::DBusCallFlags::NONE, 5000, gio::Cancellable::NONE);
    let started = bus.call_sync(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", "org.freedesktop.DBus", "StartServiceByName", Some(&(product::APP_ID, 0u32).to_variant()), None, gio::DBusCallFlags::NONE, 20000, gio::Cancellable::NONE);
    if let Err(error) = started {
        // Translators: Homebrew's output after an update, then the error: the old version quit, the new did not start.
        eprintln!("{}: {error}", tr("Vox Nubis quit, but the new version could not be started"));
        return glib::ExitCode::SUCCESS;
    }
    if old_version_mode(started_with.as_deref()) == Mode::Window {
        let _ = bus.call_sync(Some(product::APP_ID), &path, "org.gtk.Application", "Activate", Some(&glib::Variant::tuple_from_iter([platform_data()])), None, gio::DBusCallFlags::NONE, 10000, gio::Cancellable::NONE);
    }
    // Translators: Homebrew's output after an update from an older version, which was quit and started again.
    println!("{}", tr("Vox Nubis was restarted as the new version."));
    glib::ExitCode::SUCCESS
}

/// `org.gtk.Actions.Activate`'s `(sava{sv})`, built from its parts: a `Variant` in a Rust tuple is boxed, which makes
/// `(savv)`, and the app refuses that.
fn activate_args(action: &str, parameter: Option<glib::Variant>) -> glib::Variant {
    glib::Variant::tuple_from_iter([action.to_variant(), glib::Variant::array_from_iter_with_type(glib::VariantTy::VARIANT, parameter.map(|value| value.to_variant())), platform_data()])
}

/// An empty `a{sv}`, the platform data GApplication's calls carry.
fn platform_data() -> glib::Variant {
    glib::VariantDict::new(None).end()
}

/// The app's object path on the bus, as GApplication makes it from the app's ID.
fn object_path() -> String {
    format!("/{}", product::APP_ID.replace('.', "/"))
}

fn has_owner(bus: &gio::DBusConnection) -> bool {
    bus.call_sync(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", "org.freedesktop.DBus", "NameHasOwner", Some(&(product::APP_ID,).to_variant()), None, gio::DBusCallFlags::NONE, 5000, gio::Cancellable::NONE)
        .ok()
        .and_then(|reply| reply.child_value(0).get::<bool>())
        .unwrap_or(false)
}

/// The session's bus: its address from the environment, Homebrew's prefixed copy of it, or the runtime folder's.
fn session_bus() -> Option<gio::DBusConnection> {
    let address = session_bus_address(&|name| std::env::var(name).ok(), unsafe { libc::getuid() });
    gio::DBusConnection::for_address_sync(&address, gio::DBusConnectionFlags::AUTHENTICATION_CLIENT | gio::DBusConnectionFlags::MESSAGE_BUS_CONNECTION, None, gio::Cancellable::NONE).ok()
}

fn session_bus_address(variable: &dyn Fn(&str) -> Option<String>, uid: u32) -> String {
    let given = |name: &str| variable(name).filter(|value| !value.is_empty());
    if let Some(address) = given("DBUS_SESSION_BUS_ADDRESS").or_else(|| given("HOMEBREW_DBUS_SESSION_BUS_ADDRESS")) {
        return address;
    }
    let runtime = given("XDG_RUNTIME_DIR").or_else(|| given("HOMEBREW_XDG_RUNTIME_DIR")).unwrap_or_else(|| format!("/run/user/{uid}"));
    format!("unix:path={runtime}/bus")
}

/// The command line of the process that owns the app's name on the bus: its arguments, the program first, or none
/// where the bus does not say who it is or `/proc` does not show it.
fn owner_arguments(bus: &gio::DBusConnection) -> Option<Vec<String>> {
    let pid = bus
        .call_sync(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", "org.freedesktop.DBus", "GetConnectionUnixProcessID", Some(&(product::APP_ID,).to_variant()), None, gio::DBusCallFlags::NONE, 5000, gio::Cancellable::NONE)
        .ok()
        .and_then(|reply| reply.child_value(0).get::<u32>())?;
    let line = std::fs::read(format!("/proc/{pid}/cmdline")).ok().filter(|line| !line.is_empty())?;
    Some(line.split(|byte| *byte == 0).filter(|argument| !argument.is_empty()).map(|argument| String::from_utf8_lossy(argument).into_owned()).collect())
}

/// How a version without the action comes back, from the arguments it was started with (`owner_arguments`): in the
/// background where it was started hidden, by a login (`--background`) or the desktop's search (`--search-provider`),
/// else with its window; with its window too where they are unknown.
fn old_version_mode(started_with: Option<&[String]>) -> Mode {
    let hidden = started_with.is_some_and(|arguments| arguments.iter().skip(1).any(|argument| argument == "--background" || argument == "--search-provider"));
    Mode::of(!hidden)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bus_is_found_under_homebrews_names_too() {
        let none = |_: &str| None;
        assert_eq!(session_bus_address(&none, 1000), "unix:path=/run/user/1000/bus");
        let homebrew = |name: &str| (name == "HOMEBREW_DBUS_SESSION_BUS_ADDRESS").then(|| "unix:path=/run/user/1000/bus".to_string());
        assert_eq!(session_bus_address(&homebrew, 1), "unix:path=/run/user/1000/bus");
        let runtime = |name: &str| (name == "HOMEBREW_XDG_RUNTIME_DIR").then(|| "/run/user/42".to_string());
        assert_eq!(session_bus_address(&runtime, 1), "unix:path=/run/user/42/bus");
        let own = |name: &str| (name == "DBUS_SESSION_BUS_ADDRESS").then(|| "unix:abstract=x".to_string());
        assert_eq!(session_bus_address(&own, 1), "unix:abstract=x");
    }

    #[test]
    fn activate_carries_the_types_the_app_expects() {
        assert_eq!(activate_args("quit", None).type_().as_str(), "(sava{sv})");
        let restart = activate_args(ACTION, Some("/opt/vox-nubis".to_variant()));
        assert_eq!(restart.type_().as_str(), "(sava{sv})");
        assert_eq!(restart.child_value(1).child_value(0).as_variant().and_then(|value| value.get::<String>()).as_deref(), Some("/opt/vox-nubis"));
        assert_eq!(glib::Variant::tuple_from_iter([platform_data()]).type_().as_str(), "(a{sv})");
    }

    #[test]
    fn an_old_version_comes_back_as_it_was_started() {
        let started = |line: &[&str]| line.iter().map(|argument| argument.to_string()).collect::<Vec<_>>();
        let mode = |line: &[&str]| old_version_mode(Some(&started(line)));
        // From the app grid, or by hand: its window was shown, whatever Run in Background says.
        assert_eq!(mode(&["/home/linuxbrew/.linuxbrew/Caskroom/vox-nubis/1.2.0/vox-nubis/libexec/vox-nubis"]), Mode::Window);
        // At login, and by the desktop's search: hidden.
        assert_eq!(mode(&["/opt/vox-nubis/libexec/vox-nubis", "--background"]), Mode::Background);
        assert_eq!(mode(&["vox-nubis", "--search-provider"]), Mode::Background);
        // The program's own name is not an argument.
        assert_eq!(mode(&["--background"]), Mode::Window);
        // Unknown: the window, as an extra one does less harm than one that seems to have quit.
        assert_eq!(old_version_mode(None), Mode::Window);
        assert_eq!(mode(&[]), Mode::Window);
    }

    #[test]
    fn an_update_is_installed_when_the_installed_commit_is_not_the_running_one() {
        assert!(installed_update(Some("aaa"), Some("bbb")), "installed, not yet running");
        assert!(!installed_update(Some("aaa"), Some("aaa")), "only a remote commit differs: not installed yet");
        assert!(!installed_update(Some("aaa"), Some("")));
        assert!(!installed_update(None, Some("bbb")), "unknown: no restart");
        assert!(!installed_update(Some("aaa"), None));
    }

    #[test]
    fn spawn_carries_the_portals_types_and_the_latest_version() {
        let window = spawn_args("/home/ann", Mode::Window);
        assert_eq!(window.type_().as_str(), "(ayaaya{uh}a{ss}ua{sv})");
        assert_eq!(window.child_value(0).fixed_array::<u8>().unwrap(), b"/home/ann\0");
        let arguments = |args: &glib::Variant| (0..args.child_value(1).n_children()).map(|index| args.child_value(1).child_value(index).fixed_array::<u8>().unwrap().to_vec()).collect::<Vec<_>>();
        assert_eq!(arguments(&window), vec![b"vox-nubis\0".to_vec(), b"--replacing-app\0".to_vec()]);
        assert_eq!(window.child_value(4).get::<u32>(), Some(SPAWN_LATEST_VERSION));
        let background = spawn_args("/home/ann", Mode::Background);
        assert_eq!(arguments(&background).last().map(Vec::as_slice), Some(&b"--background\0"[..]));
    }

    #[test]
    fn the_object_path_is_gapplications() {
        assert_eq!(object_path(), "/dev/hviid/VoxNubis");
    }
}
