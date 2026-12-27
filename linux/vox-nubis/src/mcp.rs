//! Vox Nubis for AI agents on Linux (ARCHITECTURE.md, "Vox Nubis for AI agents"; the protocol, the tools and what they
//! may tell are the core's, `vox_core::mcp`). While Preferences, AI Agents, has it on (`aiAgents` in `settings.json`),
//! the window's process serves it on a socket of its own, only the user's: `$XDG_RUNTIME_DIR/vox-nubis/mcp.sock`, or
//! in the Flatpak the app's own runtime folder, which every process of its sandbox shares. `vox-nubis --mcp` is the
//! stdio server an agent starts: it passes each line between the agent and that socket ([`pump`]). The tools act on
//! the window as the person would. Act's (`vox_core::mcp::act`) are the core's from the account's driver; a message an
//! agent asks to send is put to the person in a dialog over the main window first ([`confirm`]).
//!
//! Vox Nubis's own lines go through the `log` facade, which keeps them for `get_log` and writes them to the standard
//! error ([`install_log`]). While AI agents are on, what else reaches the standard error is kept too
//! ([`follow_stderr`]): GLib's and GTK's lines, GStreamer's.

use std::cell::RefCell;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::{gio, glib};
use serde_json::{json, Value};
use vox_core::mcp::{self, act, views, Allowed, Connection, Handled, Request};
use vox_core::product;
use vox_linux::store::Store;

use crate::tasks;
use crate::window::Window;

thread_local! {
    static SERVER: RefCell<Option<Server>> = const { RefCell::new(None) };
    static WINDOW: RefCell<Weak<Window>> = const { RefCell::new(Weak::new()) };
    /// The AI Agents page while it shows: told each time the agents' list changes, until it answers false (gone).
    static WATCHERS: RefCell<Vec<Box<dyn Fn() -> bool>>> = const { RefCell::new(Vec::new()) };
    static MONITOR: RefCell<Option<gio::FileMonitor>> = const { RefCell::new(None) };
}

/// The standard error as it was, while it is followed ([`follow_stderr`]): the log facade writes its lines there, as
/// it keeps them itself.
static ORIGINAL_STDERR: Mutex<Option<std::fs::File>> = Mutex::new(None);

/// Installs the log facade (`vox_core::mcp::log::install`) as the process starts: every line of ours at info and
/// above kept for `get_log` and written to the standard error, past the pipe while it is followed.
pub fn install_log() {
    vox_core::mcp::log::install(|line| {
        let mut original = ORIGINAL_STDERR.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let _ = match original.as_mut() {
            Some(file) => file.write_all(line.as_bytes()),
            None => std::io::stderr().write_all(line.as_bytes()),
        };
    });
}

/// The server while it runs: its socket, and the agents connected.
struct Server {
    service: gio::SocketService,
    path: PathBuf,
    connections: Rc<RefCell<Vec<glib::WeakRef<gio::SocketConnection>>>>,
}

/// Where the window serves AI agents, and where `vox-nubis --mcp` finds it.
pub fn socket_path() -> PathBuf {
    let runtime = glib::user_runtime_dir();
    if vox_linux::autostart::sandboxed() {
        let id = std::env::var("FLATPAK_ID").unwrap_or_else(|_| product::APP_ID.to_owned());
        runtime.join("app").join(id).join("mcp.sock")
    } else {
        runtime.join("vox-nubis").join("mcp.sock")
    }
}

/// What the AI Agents page allows, from `settings.json` as it is now.
pub fn allowed() -> Allowed {
    let settings = Store::new().settings();
    Allowed { on: settings.ai_agents, interface: settings.ai_agents_interface, act: settings.ai_agents_act }
}

/// The program an agent starts to reach Vox Nubis, as this build of it is installed: in the Flatpak `flatpak run`;
/// else the program's own path, a Homebrew cask's link where it runs from the cask's versioned folder
/// (`clients::stable_program`), so an entry written for it outlives an update.
pub fn program() -> mcp::clients::Program {
    if vox_linux::autostart::sandboxed() {
        let id = std::env::var("FLATPAK_ID").unwrap_or_else(|_| product::APP_ID.to_owned());
        return mcp::clients::Program::new("flatpak", &["run", &id, "--mcp"]);
    }
    let executable = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("vox-nubis"));
    let program = mcp::clients::stable_program(&executable, |path| path.exists());
    mcp::clients::Program::new(program.to_string_lossy(), &["--mcp"])
}

/// The AI Agents page follows the agents while it shows: `watcher` answers false once its page is gone.
pub fn watch(watcher: impl Fn() -> bool + 'static) {
    WATCHERS.with(|watchers| watchers.borrow_mut().push(Box::new(watcher)));
}

fn tell_watchers() {
    let watchers = WATCHERS.with(|watchers| std::mem::take(&mut *watchers.borrow_mut()));
    let kept: Vec<Box<dyn Fn() -> bool>> = watchers.into_iter().filter(|watcher| watcher()).collect();
    WATCHERS.with(|watchers| {
        let mut watchers = watchers.borrow_mut();
        let added = std::mem::take(&mut *watchers);
        *watchers = kept;
        watchers.extend(added);
    });
}

/// The window, once made: serve while the setting is on, and follow `settings.json`, so the page's switch and an edit
/// of the file (a checking agent's test profile) each start or stop it.
pub fn attach(window: &Rc<Window>) {
    WINDOW.with(|slot| slot.replace(Rc::downgrade(window)));
    let file = gio::File::for_path(vox_core::settings::path(&Store::xdg_paths().config));
    let monitor = file.monitor_file(gio::FileMonitorFlags::NONE, gio::Cancellable::NONE).ok();
    if let Some(monitor) = &monitor {
        monitor.connect_changed(|_, _, _, event| {
            if matches!(event, gio::FileMonitorEvent::ChangesDoneHint | gio::FileMonitorEvent::Created) {
                sync();
            }
        });
    }
    MONITOR.with(|slot| slot.replace(monitor));
    sync();
}

/// Serve while Let AI Agents Use Vox Nubis is on, and stop once it is off.
pub fn sync() {
    let on = allowed().on;
    let running = SERVER.with(|server| server.borrow().is_some());
    if on && !running {
        follow_stderr(true);
        match start() {
            Ok(server) => {
                mcp::serving();
                log::info!("AI agents served at {}", server.path.display());
                SERVER.with(|slot| slot.replace(Some(server)));
            }
            Err(message) => log::warn!("AI agents cannot be served: {message}"),
        }
    } else if !on && running {
        stop();
        follow_stderr(false);
    }
    tell_watchers();
}

fn start() -> Result<Server, String> {
    use std::os::unix::fs::PermissionsExt;
    let path = socket_path();
    let folder = path.parent().ok_or("the socket has no folder")?;
    std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    if !vox_linux::autostart::sandboxed() {
        std::fs::set_permissions(folder, std::fs::Permissions::from_mode(0o700)).map_err(|error| error.to_string())?;
    }
    if path.exists() {
        // Another of the user's Vox Nubis serves it already, or one that ended left it.
        if UnixStream::connect(&path).is_ok() {
            return Err(format!("another Vox Nubis serves {}", path.display()));
        }
        std::fs::remove_file(&path).map_err(|error| error.to_string())?;
    }
    let service = gio::SocketService::new();
    let address = gio::UnixSocketAddress::new(&path);
    service.add_address(&address, gio::SocketType::Stream, gio::SocketProtocol::Default, None::<&glib::Object>).map_err(|error| error.to_string())?;
    // The user's alone, as its folder is: GIO binds it with the umask's mode.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).map_err(|error| error.to_string())?;
    let connections: Rc<RefCell<Vec<glib::WeakRef<gio::SocketConnection>>>> = Rc::default();
    let kept = connections.clone();
    service.connect_incoming(move |_, connection, _| {
        kept.borrow_mut().retain(|kept| kept.upgrade().is_some());
        kept.borrow_mut().push(connection.downgrade());
        glib::spawn_future_local(serve(connection.clone()));
        true
    });
    service.start();
    Ok(Server { service, path, connections })
}

fn stop() {
    let Some(server) = SERVER.with(|slot| slot.take()) else { return };
    server.service.stop();
    server.service.close();
    // Shut, not closed: a connection waiting for its next line cannot be closed, and shutting it ends that wait and
    // tells the agent's `vox-nubis --mcp` it is over.
    for connection in server.connections.borrow().iter().filter_map(|connection| connection.upgrade()) {
        let _ = connection.socket().shutdown(true, true);
    }
    let _ = std::fs::remove_file(&server.path);
    log::info!("AI agents no longer served");
}

/// At the application's end: the socket goes with it.
pub fn shut_down() {
    stop();
}

/// A line longer than this ends the connection: no request of the protocol's comes near it.
const LONGEST_LINE: usize = 1 << 20;

/// The next line the agent sends, without its end; none once it closes its end or sends a line too long.
async fn next_line(input: &gio::InputStream, pending: &mut Vec<u8>) -> Option<String> {
    loop {
        if let Some(end) = pending.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = pending.drain(..=end).collect();
            return Some(String::from_utf8_lossy(&line[..end]).into_owned());
        }
        if pending.len() > LONGEST_LINE {
            return None;
        }
        match input.read_bytes_future(65_536, glib::Priority::DEFAULT).await {
            Ok(bytes) if !bytes.is_empty() => pending.extend_from_slice(&bytes),
            _ => return None,
        }
    }
}

/// One agent: each line it sends answered in turn, a tool's once it is done.
async fn serve(connection: gio::SocketConnection) {
    let input = connection.input_stream();
    let output = connection.output_stream();
    let mut pending = Vec::new();
    let mut agent = Connection::new();
    log::info!("an AI agent connected");
    tell_watchers();
    while let Some(line) = next_line(&input, &mut pending).await {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let answer = match agent.handle(line, allowed(), product::VERSION) {
            Handled::Reply(reply) => reply,
            Handled::Call { request, tool, arguments } => {
                tell_watchers();
                let arguments: Value = serde_json::from_str(&arguments).unwrap_or_else(|_| json!({}));
                run(&request, &tool, &arguments).await
            }
            Handled::Nothing => continue,
        };
        tell_watchers();
        if output.write_all_future(format!("{answer}\n").into_bytes(), glib::Priority::DEFAULT).await.is_err() {
            break;
        }
    }
    let _ = connection.close_future(glib::Priority::DEFAULT).await;
    drop(agent);
    log::info!("an AI agent left");
    tell_watchers();
}

fn window() -> Option<Rc<Window>> {
    WINDOW.with(|slot| slot.borrow().upgrade())
}

/// Waits for a motion to end, as the window's own take at most this long.
async fn settle(milliseconds: u64) {
    glib::timeout_future(Duration::from_millis(milliseconds)).await;
}

/// Runs a tool and makes its result for `request`.
async fn run(request: &Request, tool: &str, arguments: &Value) -> String {
    let Some(window) = window() else { return request.text("Vox Nubis's window is not made yet.", true) };
    if mcp::is_read(tool) {
        // Read's answers are the core's, from the account's driver: the window says only which conversation is open.
        let (driver, open) = (window.driver().clone(), window.agents_shown().open);
        let (reading, tool, arguments) = (request.clone(), tool.to_owned(), arguments.clone());
        let read = tasks::runtime().spawn(async move { mcp::read::answer(&reading, &tool, &arguments, &driver, open.as_deref()).await });
        return read.await.unwrap_or_else(|_| request.text("Reading failed inside Vox Nubis.", true));
    }
    if mcp::is_act(tool) {
        // Act's are the core's too, as intents of the agent's; a message waits for the person's answer here.
        let driver = window.driver().clone();
        let (acting, tool, arguments, settings) = (request.clone(), tool.to_owned(), arguments.clone(), window.store.settings());
        let prepared = tasks::runtime().spawn(async move { act::prepare(&acting, &tool, &arguments, &driver, &settings).await }).await;
        return match prepared {
            Ok(act::Prepared::Answered(line)) => line,
            Ok(act::Prepared::Confirm(asked)) => {
                let answer = confirm(&window, &asked).await;
                // Always Allow: kept, and listed on the AI Agents page to take back.
                if let (act::Answer::Always, Some(allowance)) = (answer, &asked.allowance) {
                    let mut settings = window.store.settings();
                    if settings.allow_agent(allowance) && window.store.save_settings(&settings).is_err() {
                        log::warn!("AI agents: an allowance could not be kept");
                    }
                }
                let id = asked.id;
                let line = tasks::runtime().spawn(async move { act::answered(id, answer).await }).await.ok().flatten();
                line.unwrap_or_else(|| request.text("The message no longer waited for the person: nothing was sent.", true))
            }
            Err(_) => request.text("Acting failed inside Vox Nubis.", true),
        };
    }
    match tool {
        "get_state" => {
            // Right after a start, the account's first state rather than "signed out" while it loads.
            let driver = window.driver().clone();
            let _ = tasks::runtime().spawn(async move { mcp::first_state(&driver).await.is_some() }).await;
            let list = views::window_list(&window.app, window.driver().account_key().as_ref());
            request.data(&views::with_accounts(views::state(&shown(&window), &list, product::VERSION), &window.app.accounts()), true)
        }
        "list_conversations" => {
            let list = views::window_list(&window.app, window.driver().account_key().as_ref());
            let shown = window.agents_shown();
            let offset = arguments.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
            let limit = arguments.get("limit").and_then(Value::as_u64).unwrap_or(100) as usize;
            request.data(&views::conversations(&list, &shown.rows, shown.open.as_deref(), offset, limit), true)
        }
        "open_conversation" => {
            let list = views::window_list(&window.app, window.driver().account_key().as_ref());
            let token = arguments.get("token").and_then(Value::as_str).unwrap_or_default();
            let conversation = match views::openable(&list, token) {
                Ok(conversation) => conversation.clone(),
                Err(refusal) => return request.text(&refusal, true),
            };
            if window.session().is_none() {
                return request.text("No account is signed in.", true);
            }
            window.window.present();
            window.open_conversation(token);
            settle(600).await;
            if window.agents_shown().open.as_deref() != Some(token) {
                return request.text(&format!("{token} did not open."), true);
            }
            request.data(&json!({ "opened": token, "title": conversation.display_name }), true)
        }
        "open_settings" => {
            let page = arguments.get("page").and_then(Value::as_str).unwrap_or_default();
            if !vox_core::settings_rows::Page::ALL.iter().any(|known| known.key() == page) {
                return request.text(&format!("Preferences has no page {page}."), true);
            }
            crate::preferences::show_page(&window, page);
            settle(500).await;
            request.text(&format!("Preferences shows {page}."), false)
        }
        "get_settings" => request.data(&views::settings(&window.store.settings()), false),
        "set_setting" => match act::set_setting(arguments, &window.store.settings(), vox_core::settings_rows::Platform::Linux) {
            Ok((changed, words)) => {
                if window.store.save_settings(&changed).is_err() {
                    return request.text("The settings could not be kept.", true);
                }
                let key = arguments.get("key").and_then(Value::as_str).unwrap_or_default();
                // Each is read where it is used; the Archived badge is drawn again, and an open Preferences follows.
                if key == "archivedBadgeAll" {
                    window.render_list();
                }
                crate::preferences::follow_agent(key, &changed);
                request.text(&words, false)
            }
            Err(refusal) => request.text(&refusal, true),
        },
        "get_log" => {
            let lines = arguments.get("lines").and_then(Value::as_u64).unwrap_or(100) as usize;
            request.text(&mcp::log::text(&mcp::log::kept(), lines, &views::every_sensitive_token(&window.app)), false)
        }
        "screenshot" => screenshot(request, &window, arguments.get("window").and_then(Value::as_str).unwrap_or("main")).await,
        other => request.text(&format!("Vox Nubis on Linux has no tool {other}."), true),
    }
}

/// Asks the person before an agent's message (or status message) goes (`act::Confirmation`), in a dialog over the
/// main window, shown first where it was closed: the agent's name and where it goes in the heading, the whole text,
/// Cancel and Send; for an action of the second kind Don't Allow, Allow Once and Always Allow for the agent. The
/// refusal is the default, for Return and Escape alike: the dialog comes unasked, perhaps while the person is typing,
/// and a Return meant for the composer must not send the agent's words. After the wait it closes itself, as not
/// answered.
async fn confirm(window: &Rc<Window>, asked: &act::Confirmation) -> act::Answer {
    window.window.present();
    let dialog = adw::AlertDialog::builder().heading(asked.heading.as_str()).body(asked.body.as_str()).build();
    dialog.add_response("cancel", &asked.decline);
    if let Some(always) = &asked.always {
        dialog.add_response("always", always);
    }
    dialog.add_response("confirm", &asked.confirm);
    dialog.set_response_appearance("confirm", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let (sender, receiver) = async_channel::bounded(1);
    let timer: Rc<std::cell::Cell<Option<glib::SourceId>>> = Rc::default();
    let waited = sender.clone();
    let fired = timer.clone();
    timer.set(Some(glib::timeout_add_local_once(
        asked.wait,
        glib::clone!(
            #[weak]
            dialog,
            move || {
                fired.take();
                let _ = waited.try_send(act::Answer::NoAnswer);
                dialog.force_close();
            }
        ),
    )));
    dialog.connect_response(None, move |_, response| {
        let _ = sender.try_send(match response {
            "confirm" => act::Answer::Confirmed,
            "always" => act::Answer::Always,
            _ => act::Answer::Declined,
        });
    });
    dialog.present(Some(&window.window));
    let answer = receiver.recv().await.unwrap_or(act::Answer::NoAnswer);
    if let Some(timer) = timer.take() {
        timer.remove();
    }
    answer
}

/// What the window shows, for `get_state`.
fn shown(window: &Rc<Window>) -> views::Shown {
    let shown = window.agents_shown();
    let account = window.session().map(|session| (session.account.server.clone(), session.account.user_id.clone()));
    let mut windows = Vec::new();
    if window.window.is_visible() {
        windows.push(views::WindowShown { kind: "main".into(), width: window.window.width(), height: window.window.height(), focused: window.window.is_active(), conversation: shown.open.clone() });
    }
    if let Some(preferences) = crate::preferences::open_window() {
        windows.push(views::WindowShown { kind: "settings".into(), width: preferences.width(), height: preferences.height(), focused: preferences.is_active(), conversation: None });
    }
    let first = window.driver().account_key();
    let call = window.app.calls().current_call().map(|key| views::window_name(first.as_ref(), &key));
    if let Some(call_window) = call.as_deref().and_then(|token| window.call_window_in_front().map(|shown| (token, shown))) {
        windows.push(views::WindowShown { kind: "call".into(), width: call_window.1.width(), height: call_window.1.height(), focused: call_window.1.is_active(), conversation: Some(call_window.0.to_owned()) });
    }
    views::Shown {
        platform: format!("linux ({})", std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default()),
        account,
        connection: shown.connection.to_owned(),
        open: shown.open,
        panels: shown.panels,
        filter: shown.filter,
        order: shown.order,
        call,
        windows,
    }
}

/// A picture of the main window or Preferences, the sensitive conversations' rows covered; none while one is open or
/// in the call, whose messages or name it would show.
async fn screenshot(request: &Request, window: &Rc<Window>, which: &str) -> String {
    let (shown, covered): (gtk::Widget, Vec<gtk::Widget>) = match which {
        "main" => {
            // The conversation open and the call, on whichever account each is.
            let open = window.open_key();
            let call = window.app.calls().current_call();
            if open.iter().chain(call.iter()).any(|key| window.app.is_sensitive(key)) {
                return request.text("A sensitive conversation is open or in the call: no picture of the main window is taken while it is.", true);
            }
            if !window.window.is_visible() {
                return request.text("The main window is closed: Vox Nubis runs in the background. open_conversation shows it again.", true);
            }
            (window.window.clone().upcast(), window.sensitive_widgets())
        }
        "settings" => match crate::preferences::open_window() {
            Some(preferences) => (preferences.upcast(), Vec::new()),
            None => return request.text("Preferences is not open: open_settings opens it.", true),
        },
        _ => return request.text("window is main or settings.", true),
    };
    match picture(&shown, &covered).await {
        Some(png) => request.picture(&png, &format!("Vox Nubis's {which} window, {} by {} points{}.", shown.width(), shown.height(), if covered.is_empty() { "" } else { ", sensitive conversations covered" })),
        None => request.text("The window could not be drawn: it may not be shown yet.", true),
    }
}

/// A picture of `shown` as it is drawn now, as a PNG, with each of `covered` painted over.
async fn picture(shown: &gtk::Widget, covered: &[gtk::Widget]) -> Option<Vec<u8>> {
    let (width, height) = (shown.width(), shown.height());
    if width <= 0 || height <= 0 {
        return None;
    }
    // A window keeps no drawing of itself to read (Preferences' came out empty): the paintable gets one as the
    // window is drawn again.
    let paintable = gtk::WidgetPaintable::new(Some(shown));
    shown.queue_draw();
    let started = std::time::Instant::now();
    loop {
        settle(50).await;
        let drawn = gtk::Snapshot::new();
        paintable.snapshot(&drawn, width as f64, height as f64);
        if let Some(node) = drawn.to_node() {
            let snapshot = gtk::Snapshot::new();
            snapshot.append_node(&node);
            let cover = gtk::gdk::RGBA::new(0.5, 0.5, 0.5, 1.0);
            for widget in covered {
                if let Some(bounds) = widget.compute_bounds(shown) {
                    snapshot.append_color(&cover, &bounds);
                }
            }
            let node = snapshot.to_node()?;
            let renderer = shown.native()?.renderer()?;
            let texture = renderer.render_texture(&node, Some(&gtk::graphene::Rect::new(0.0, 0.0, width as f32, height as f32)));
            return Some(texture.save_to_png_bytes().to_vec());
        }
        if started.elapsed() > Duration::from_secs(1) {
            return None;
        }
    }
}

/// Keeps what reaches Vox Nubis's standard error for `get_log` (`on`), passing it on as before, or stops: the lines of
/// GLib, GTK and GStreamer, which do not go through the log facade (whose own lines go to the standard error as it
/// was, past the pipe). The standard error becomes a pipe a thread reads; turned off, it is the one it was, and the
/// thread ends with the pipe. Only while AI Agents is on: a crash's last words could be left in the pipe as the
/// process ends.
fn follow_stderr(on: bool) {
    use std::os::fd::{AsRawFd, FromRawFd};
    let mut original = ORIGINAL_STDERR.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if on == original.is_some() {
        return;
    }
    if !on {
        if let Some(kept) = original.take() {
            // SAFETY: both descriptors are open; the pipe's writing end closes with it, which ends the thread.
            unsafe { libc::dup2(kept.as_raw_fd(), libc::STDERR_FILENO) };
        }
        return;
    }
    let mut ends = [0; 2];
    // SAFETY: plain descriptor calls; each one opened here is owned below or closed on failure.
    unsafe {
        if libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC) != 0 {
            return;
        }
        let kept = libc::fcntl(libc::STDERR_FILENO, libc::F_DUPFD_CLOEXEC, 3);
        let passed = libc::fcntl(libc::STDERR_FILENO, libc::F_DUPFD_CLOEXEC, 3);
        if kept < 0 || passed < 0 || libc::dup2(ends[1], libc::STDERR_FILENO) < 0 {
            for descriptor in [ends[0], ends[1], kept, passed] {
                if descriptor >= 0 {
                    libc::close(descriptor);
                }
            }
            return;
        }
        libc::close(ends[1]);
        let reading = std::fs::File::from_raw_fd(ends[0]);
        let mut passing = std::fs::File::from_raw_fd(passed);
        *original = Some(std::fs::File::from_raw_fd(kept));
        std::thread::spawn(move || {
            let mut reading = BufReader::new(reading);
            let mut line = Vec::new();
            while reading.read_until(b'\n', &mut line).is_ok_and(|read| read > 0) {
                let _ = passing.write_all(&line);
                mcp::log::keep(&String::from_utf8_lossy(&line));
                line.clear();
            }
        });
    }
}

/// `vox-nubis --mcp`: the stdio server an agent starts. Each line from the agent goes to the window's socket and each
/// line from it back, until either side ends. Where nothing serves, the window is started if AI Agents is on.
pub fn pump() -> glib::ExitCode {
    let path = socket_path();
    let stream = match UnixStream::connect(&path) {
        Ok(stream) => stream,
        Err(_) if !allowed().on => {
            eprintln!("Vox Nubis's AI agents are off. Turn on Let AI Agents Use Vox Nubis in Vox Nubis's Preferences, AI Agents.");
            return glib::ExitCode::FAILURE;
        }
        // In the Flatpak a window started here would run in this command's sandbox, and end with it.
        Err(_) if vox_linux::autostart::sandboxed() => {
            eprintln!("Vox Nubis is not running: open Vox Nubis first, then start this command again.");
            return glib::ExitCode::FAILURE;
        }
        Err(_) => match start_window_and_wait(&path) {
            Some(stream) => stream,
            None => {
                eprintln!("Vox Nubis did not start serving {} within 20 seconds.", path.display());
                return glib::ExitCode::FAILURE;
            }
        },
    };
    let Ok(mut to_window) = stream.try_clone() else { return glib::ExitCode::FAILURE };
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        for line in stdin.lock().lines() {
            let Ok(line) = line else { break };
            if writeln!(to_window, "{line}").is_err() {
                break;
            }
        }
        // The agent is done: the window sees the end, answers what is in flight and closes its side.
        let _ = to_window.shutdown(std::net::Shutdown::Write);
    });
    let mut stdout = std::io::stdout();
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { break };
        if writeln!(stdout, "{line}").and_then(|_| stdout.flush()).is_err() {
            break;
        }
    }
    glib::ExitCode::SUCCESS
}

/// Starts Vox Nubis in the background, apart from this process, and waits for its socket.
fn start_window_and_wait(path: &std::path::Path) -> Option<UnixStream> {
    let program = std::env::current_exe().ok()?;
    let mut command = std::process::Command::new(program);
    command.arg("--background").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    {
        use std::os::unix::process::CommandExt;
        // A process group of its own, so it stays when the agent's ends.
        command.process_group(0);
    }
    command.spawn().ok()?;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(20) {
        if let Ok(stream) = UnixStream::connect(path) {
            return Some(stream);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_socket_is_the_users_own_runtime_folders() {
        let path = socket_path();
        assert_eq!(path.file_name().and_then(|name| name.to_str()), Some("mcp.sock"));
        assert!(path.starts_with(glib::user_runtime_dir()));
        assert!(program().line().ends_with("--mcp"));
    }
}
