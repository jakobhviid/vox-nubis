//! The call window (DESIGN.md, "The call window"): a tile per participant and the controls, beside the chat.
//!
//! The call itself is `vox-call`'s; the microphone, speakers and camera are GStreamer's (`vox_linux::media`), on a
//! thread of their own that moves 10 ms frames between them and the call, so the window never carries audio.
//!
//! Where the conversation asks for recording consent, the window asks first ("This call may be recorded") and
//! joins only once the person agrees.

use crate::tasks;
use crate::window::{Session, Window};
use adw::prelude::*;
use gtk::glib;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use vox_call::audio::Processing;
use vox_call::call::{Call, CallEvent, CallOptions, Participant};
use vox_call::controller::PeerKey;
use vox_core::calls::Generation;
use vox_core::talk_api::conversations::Conversation;

/// The latest call's video, for the About window's debug information: the codecs it offered, then a line per stream
/// with its codec and what encodes or decodes it.
static CALL_VIDEO: std::sync::Mutex<std::collections::BTreeMap<String, String>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// [`CALL_VIDEO`] as text, a line each; empty before any call.
pub fn call_video() -> String {
    CALL_VIDEO.lock().map(|lines| lines.values().cloned().collect::<Vec<_>>().join("\n")).unwrap_or_default()
}

fn note_call_video(key: String, line: String) {
    if let Ok(mut lines) = CALL_VIDEO.lock() {
        lines.insert(key, line);
    }
}

struct Tile {
    frame: gtk::Box,
    picture: gtk::Picture,
    avatar: adw::Avatar,
    name: gtk::Label,
    muted: gtk::Image,
    hand: gtk::Label,
    /// Whether their camera is on, as they tell: off, the avatar shows, whatever frames still come (a camera
    /// turned off in Talk's web client still sends a black one about every second).
    camera_on: std::cell::Cell<bool>,
}

pub struct CallWindow {
    window: adw::Window,
    grid: gtk::FlowBox,
    /// One's own tile in a corner, over the other's, while the call has one other tile (`arrange`).
    corner: gtk::Box,
    status: gtk::Label,
    call: RefCell<Option<Arc<Call>>>,
    /// The call's own Nextcloud session, to tell the server this client left.
    client: RefCell<Option<vox_core::talk_api::Client>>,
    /// Which of this client's calls this window is (`vox_core::calls`): what it reports names it.
    generation: Generation,
    tiles: RefCell<HashMap<String, Tile>>,
    own_tile: Tile,
    running: Arc<AtomicBool>,
    /// Torn down: media stopped, the call handed over to be left.
    open: std::cell::Cell<bool>,
    /// The window is closed or closing.
    closed: std::cell::Cell<bool>,
    last_frame: RefCell<HashMap<String, std::time::Instant>>,
    /// The screen being shared, and whether its frames still flow.
    screen: RefCell<Option<(vox_linux::media::ScreenShare, Arc<AtomicBool>)>>,
    title: adw::WindowTitle,
    camera_on: Arc<AtomicBool>,
    mute_button: gtk::ToggleButton,
    /// The camera's button, turned off and made unavailable when there is no camera.
    camera_button: RefCell<Option<gtk::ToggleButton>>,
    /// When the first connection came up: the call's length counts from there.
    connected_at: std::cell::Cell<Option<std::time::Instant>>,
    /// While the HPB connection is taken up again: the subtitle says so rather than the call's length.
    reconnecting: std::cell::Cell<bool>,
    /// The main window and the call's conversation, to follow a move to another call (breakout rooms).
    parent: std::rc::Weak<Window>,
    token: String,
    /// The header's recording indicator, shown while the call is recorded.
    recording: gtk::Label,
    /// The last line of live transcription, when it is on.
    caption: gtk::Label,
    transcription_button: gtk::ToggleButton,
    /// This client's session in the call, to name its own lines of transcription.
    own_session: RefCell<String>,
    /// How pictures are drawn here (`video`).
    video: crate::video::VideoDisplay,
    /// Lines already logged in this call, so each video path is logged once.
    logged: RefCell<std::collections::HashSet<String>>,
}

/// The processing for the setting: off leaves the microphone as the system gives it (its own processing, if any).
fn processing(name: &str) -> Processing {
    match name {
        "webrtc" => Processing::WebRtc,
        "off" | "platform" => Processing::Platform,
        _ => Processing::RnNoise,
    }
}

fn tile(name: &str, avatar_name: &str) -> Tile {
    let picture = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).visible(false).hexpand(true).vexpand(true).build();
    let avatar = adw::Avatar::new(96, Some(avatar_name), true);
    avatar.set_valign(gtk::Align::Center);
    avatar.set_vexpand(true);
    let label = gtk::Label::builder().label(name).ellipsize(gtk::pango::EllipsizeMode::End).build();
    let muted = gtk::Image::builder().icon_name("microphone-disabled-symbolic").visible(false).build();
    let hand = gtk::Label::builder().label("✋").visible(false).build();
    let bar = gtk::Box::builder().spacing(6).margin_start(10).margin_end(10).margin_bottom(8).build();
    bar.append(&muted);
    bar.append(&label);
    bar.append(&hand);
    let overlay = gtk::Overlay::new();
    let stack = gtk::Box::new(gtk::Orientation::Vertical, 0);
    stack.append(&avatar);
    stack.append(&picture);
    overlay.set_child(Some(&stack));
    bar.set_valign(gtk::Align::End);
    overlay.add_overlay(&bar);
    let frame = gtk::Box::builder().css_classes(["call-tile"]).width_request(320).height_request(200).build();
    frame.set_overflow(gtk::Overflow::Hidden);
    frame.append(&overlay);
    overlay.set_hexpand(true);
    Tile { frame, picture, avatar, name: label, muted, hand, camera_on: std::cell::Cell::new(true) }
}

/// What the header says of the call's recording (`talk_api::signaling::recording`), if anything.
fn recording_label(status: u8) -> Option<&'static str> {
    use vox_core::talk_api::signaling::recording;
    match status {
        recording::VIDEO | recording::AUDIO => Some("Recording"),
        recording::STARTING_VIDEO | recording::STARTING_AUDIO => Some("Recording Soon"),
        recording::FAILED => Some("Recording Failed"),
        _ => None,
    }
}

/// Whether joining the conversation's call asks the person to agree to being recorded first.
pub fn needs_consent(session: &Session, conversation: &Conversation) -> bool {
    let talk = session.talk();
    let setting = talk.config.pointer("/call/recording-consent").and_then(|value| value.as_u64()).unwrap_or(0);
    talk.has("recording-consent") && conversation.needs_recording_consent(setting)
}

/// What the call window says when a call ended without this client leaving (`CallEvent::Ended`).
fn ended_label(reason: &str) -> String {
    if reason == "ended for everyone" {
        "A moderator ended the call for everyone".to_string()
    } else if reason.starts_with("signaling") {
        "The connection to the call was lost".to_string()
    } else {
        format!("The call ended ({reason})")
    }
}

impl CallWindow {
    pub fn start(parent: &Rc<Window>, generation: Generation, session: Session, conversation: Conversation, video: bool) -> Rc<Self> {
        let window = adw::Window::builder().title(format!("Call: {}", conversation.display_name)).default_width(900).default_height(620).build();
        if let Some(app) = parent.window.application() {
            window.set_application(Some(&app));
        }
        let grid = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).homogeneous(true).min_children_per_line(1).max_children_per_line(1).row_spacing(8).column_spacing(8).margin_start(12).margin_end(12).margin_top(12).build();
        let status = gtk::Label::builder().label("Joining…").css_classes(["dim-label"]).build();
        let own_tile = tile(&format!("{} (you)", session.account.display_name), &session.account.display_name);
        grid.append(&own_tile.frame);
        let this = Rc::new(CallWindow {
            window,
            grid,
            corner: gtk::Box::builder().halign(gtk::Align::End).valign(gtk::Align::End).margin_end(20).margin_bottom(12).css_classes(["call-corner"]).build(),
            status,
            call: RefCell::new(None),
            client: RefCell::new(None),
            generation,
            tiles: RefCell::new(HashMap::new()),
            own_tile,
            running: Arc::new(AtomicBool::new(true)),
            open: std::cell::Cell::new(true),
            closed: std::cell::Cell::new(false),
            last_frame: RefCell::new(HashMap::new()),
            screen: RefCell::new(None),
            title: adw::WindowTitle::new(&conversation.display_name, "Joining"),
            camera_on: Arc::new(AtomicBool::new(video)),
            camera_button: RefCell::new(None),
            mute_button: gtk::ToggleButton::builder().icon_name("audio-input-microphone-symbolic").tooltip_text("Mute").css_classes(["circular"]).build(),
            connected_at: std::cell::Cell::new(None),
            reconnecting: std::cell::Cell::new(false),
            parent: Rc::downgrade(parent),
            token: conversation.token.clone(),
            recording: gtk::Label::builder().label("Recording").css_classes(["recording-indicator"]).tooltip_text("This call is being recorded").visible(false).build(),
            caption: gtk::Label::builder().wrap(true).justify(gtk::Justification::Center).margin_start(12).margin_end(12).visible(false).build(),
            transcription_button: gtk::ToggleButton::builder().icon_name("media-view-subtitles-symbolic").tooltip_text("Live Transcription").css_classes(["circular"]).build(),
            own_session: RefCell::new(String::new()),
            video: crate::video::VideoDisplay::new(&gtk::prelude::WidgetExt::display(&parent.window)),
            logged: RefCell::new(std::collections::HashSet::new()),
        });
        let talk = session.talk();
        this.build(video, talk.config.pointer("/call/live-transcription").and_then(|value| value.as_bool()).unwrap_or(false));
        this.window.present();
        if needs_consent(&session, &conversation) {
            this.status.set_label("Waiting for your consent");
            let dialog = adw::AlertDialog::new(
                Some("This call may be recorded"),
                Some("Moderators can record this conversation's calls. Join only if you agree to being recorded."),
            );
            dialog.add_responses(&[("cancel", "Cancel"), ("join", "Agree and Join")]);
            dialog.set_response_appearance("join", adw::ResponseAppearance::Suggested);
            dialog.set_default_response(Some("join"));
            dialog.set_close_response("cancel");
            dialog.connect_response(None, glib::clone!(
                #[weak]
                this,
                #[weak]
                parent,
                move |_, response| {
                    if response == "join" && parent.call_agreed(this.generation) {
                        this.join(&parent, session.clone(), &conversation, video, true);
                    } else {
                        this.close_window();
                    }
                }
            ));
            dialog.present(Some(&this.window));
        } else {
            this.join(parent, session, &conversation, video, false);
        }
        this
    }

    /// Joins the call, with `recording_consent` where the person agreed to being recorded.
    fn join(self: &Rc<Self>, parent: &Rc<Window>, session: Session, conversation: &Conversation, video: bool, recording_consent: bool) {
        let this = self.clone();
        this.status.set_label("Joining…");
        let settings = parent.store.settings();
        let chosen = |name: &str| (!name.is_empty()).then(|| name.to_string());
        let devices = (chosen(&settings.microphone), chosen(&settings.speakers), chosen(&settings.camera));
        // The camera can be turned on in a call started as audio: the call sends video whenever the camera is on, and
        // starts with it off (its capture runs only while it is on).
        let mut options = CallOptions {
            audio: true,
            video: true,
            nick: session.account.display_name.clone(),
            silent: false,
            processing: processing(&settings.noise_suppression),
            recording_consent,
            ..Default::default()
        };
        let decoder_plan = this.video.decoder_plan();
        // A Nextcloud session of the call's own (talk-api, `Client::fresh_session`); a clone shares it, to leave with.
        let client = session.client.fresh_session();
        let leave_client = client.clone();
        let token = conversation.token.clone();
        let generation = this.generation;
        let (events_tx, events_rx) = async_channel::unbounded::<CallEvent>();
        tasks::run(async move {
            // The probe may still be running: waited for off the window's thread.
            let factories = tokio::task::spawn_blocking(move || (decoder_plan.factory(), vox_linux::encoder::encoder_factory(vox_linux::probe::probe()))).await.ok();
            if let Some((decoders, encoders)) = factories {
                options.video_decoder = Some(decoders);
                options.video_encoders = Some(encoders);
            }
            options.codecs = vox_call::codecs::codecs_from_env();
            if let Ok(mut lines) = CALL_VIDEO.lock() {
                lines.clear();
            }
            let (call, mut events) = Call::start(client, &token, options).await.map_err(|error| error.to_string())?;
            if !video {
                call.set_camera(false);
            }
            tasks::runtime().spawn(async move {
                while let Some(event) = events.recv().await {
                    if events_tx.send(event).await.is_err() {
                        break;
                    }
                }
            });
            Ok::<_, String>(Arc::new(call))
        }, glib::clone!(
            #[weak]
            parent,
            #[strong]
            this,
            move |result| match result {
                Ok(call) => {
                    // Hung up, or replaced, while joining: the main window leaves the call that arrived.
                    if !parent.call_joined(generation, &this.token, call.clone(), leave_client.clone()) {
                        return;
                    }
                    *this.call.borrow_mut() = Some(call.clone());
                    *this.client.borrow_mut() = Some(leave_client);
                    // What the person set while joining holds: muted stays muted, a camera turned off stays off.
                    if this.mute_button.is_active() {
                        call.set_muted(true);
                    }
                    if video && !this.camera_on.load(Ordering::Relaxed) {
                        call.set_camera(false);
                    } else if !video && this.camera_on.load(Ordering::Relaxed) {
                        call.set_camera(true);
                    }
                    this.start_media(call, devices);
                }
                Err(error) => {
                    if this.open.get() {
                        this.status.set_label(&format!("Could not join: {error}"));
                        this.title.set_subtitle("Could not join");
                    }
                    parent.call_failed(generation);
                }
            }
        ));
        // Looked up per event, so the loop does not keep a closed window alive.
        let weak = Rc::downgrade(&this);
        glib::spawn_future_local(async move {
            while let Ok(event) = events_rx.recv().await {
                let Some(this) = weak.upgrade() else { break };
                this.on_event(event);
            }
        });
    }

    pub fn generation(&self) -> Generation {
        self.generation
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn present(&self) {
        self.window.present();
    }

    /// Closes the window (once), which hangs the call up.
    pub fn close_window(&self) {
        if !self.closed.replace(true) {
            self.window.close();
        }
    }

    /// Whether the camera is on, so a moved call keeps it.
    pub fn camera_on(&self) -> bool {
        self.camera_on.load(Ordering::Relaxed)
    }

    /// Hanging up, here: the media stops at once, and the call with its session is handed over to be left (the
    /// main window tells the server). Only the first time; `None` when joining has not brought a call yet.
    pub fn tear_down(&self) -> Option<(Arc<Call>, vox_core::talk_api::Client)> {
        if !self.open.replace(false) {
            return None;
        }
        self.running.store(false, Ordering::Relaxed);
        self.stop_screen_share();
        let call = self.call.borrow_mut().take()?;
        let client = self.client.borrow_mut().take()?;
        Some((call, client))
    }

    fn build(self: &Rc<Self>, video: bool, live_transcription: bool) {
        let mute = self.mute_button.clone();
        mute.connect_toggled(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |button| {
                let muted = button.is_active();
                button.set_icon_name(if muted { "microphone-disabled-symbolic" } else { "audio-input-microphone-symbolic" });
                this.own_tile.muted.set_visible(muted);
                if let Some(call) = this.call.borrow().as_ref() {
                    call.set_muted(muted);
                }
            }
        ));
        let camera = gtk::ToggleButton::builder().icon_name(if video { "camera-video-symbolic" } else { "camera-disabled-symbolic" }).active(video).tooltip_text("Camera").css_classes(["circular"]).build();
        camera.connect_toggled(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |button| {
                let on = button.is_active();
                button.set_icon_name(if on { "camera-video-symbolic" } else { "camera-disabled-symbolic" });
                this.camera_on.store(on, Ordering::Relaxed);
                // One's own tile shows the avatar while the camera is off, and until its first picture once on.
                this.own_tile.picture.set_visible(false);
                if !on {
                    this.own_tile.avatar.set_visible(true);
                }
                if let Some(call) = this.call.borrow().as_ref() {
                    call.set_camera(on);
                }
            }
        ));
        *self.camera_button.borrow_mut() = Some(camera.clone());
        let hand = gtk::ToggleButton::builder().label("✋").tooltip_text("Raise Hand").css_classes(["circular"]).build();
        hand.connect_toggled(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |button| {
                this.own_tile.hand.set_visible(button.is_active());
                if let Some(call) = this.call.borrow().as_ref() {
                    call.raise_hand(button.is_active());
                }
            }
        ));
        let share = gtk::ToggleButton::builder().icon_name("video-display-symbolic").tooltip_text("Share Screen").css_classes(["circular"]).build();
        share.connect_toggled(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |button| {
                if button.is_active() {
                    this.start_screen_share(button);
                } else {
                    this.stop_screen_share();
                }
            }
        ));
        let reactions = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        for emoji in ["👍", "❤️", "😂", "👏", "🎉"] {
            let button = gtk::Button::builder().label(emoji).css_classes(["flat"]).build();
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| {
                    if let Some(call) = this.call.borrow().as_ref() {
                        call.send_reaction(emoji);
                    }
                }
            ));
            reactions.append(&button);
        }
        let react = gtk::MenuButton::builder().icon_name("face-smile-symbolic").tooltip_text("React").popover(&gtk::Popover::builder().child(&reactions).build()).css_classes(["circular"]).build();
        let transcription = self.transcription_button.clone();
        transcription.set_visible(live_transcription);
        transcription.connect_toggled(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |button| {
                if let Some(call) = this.call.borrow().as_ref() {
                    call.set_live_transcription(button.is_active());
                }
                if !button.is_active() {
                    this.caption.set_visible(false);
                }
            }
        ));
        let leave = gtk::Button::builder().icon_name("call-stop-symbolic").tooltip_text("Leave Call").css_classes(["circular", "call-hang-up"]).build();
        leave.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.close_window()
        ));
        let controls = gtk::Box::builder().spacing(12).halign(gtk::Align::Center).margin_top(12).margin_bottom(12).build();
        for control in [mute.upcast_ref::<gtk::Widget>(), camera.upcast_ref(), share.upcast_ref(), hand.upcast_ref(), react.upcast_ref(), transcription.upcast_ref(), leave.upcast_ref()] {
            control.set_size_request(48, 48);
            controls.append(control);
        }
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let scrolled = gtk::ScrolledWindow::builder().child(&self.grid).vexpand(true).build();
        let stage = gtk::Overlay::builder().child(&scrolled).vexpand(true).build();
        stage.add_overlay(&self.corner);
        column.append(&stage);
        column.append(&self.caption);
        column.append(&self.status);
        column.append(&controls);
        let view = adw::ToolbarView::new();
        let header = adw::HeaderBar::builder().title_widget(&self.title).build();
        header.pack_start(&self.recording);
        view.add_top_bar(&header);
        view.set_content(Some(&column));
        self.window.set_content(Some(&view));
        // Talk's own keys in a call: M mutes, V turns the camera on or off, R raises the hand. The call window has no
        // text field, so single keys are safe here.
        mute.set_tooltip_text(Some("Mute (M)"));
        camera.set_tooltip_text(Some("Camera (V)"));
        hand.set_tooltip_text(Some("Raise Hand (R)"));
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            mute,
            #[weak]
            camera,
            #[weak]
            hand,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, modifiers| {
                if modifiers.intersects(gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::ALT_MASK | gtk::gdk::ModifierType::SUPER_MASK) {
                    return glib::Propagation::Proceed;
                }
                let button = match key.to_lower() {
                    gtk::gdk::Key::m => &mute,
                    gtk::gdk::Key::v if camera.is_sensitive() => &camera,
                    gtk::gdk::Key::r => &hand,
                    _ => return glib::Propagation::Proceed,
                };
                button.set_active(!button.is_active());
                glib::Propagation::Stop
            }
        ));
        self.window.add_controller(keys);
        glib::timeout_add_seconds_local(1, glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move || {
                // Ended, the subtitle says so rather than counting on.
                if let (Some(since), true, false) = (this.connected_at.get(), this.running.load(Ordering::Relaxed), this.reconnecting.get()) {
                    let seconds = since.elapsed().as_secs();
                    let length = if seconds >= 3600 { format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60) } else { format!("{}:{:02}", seconds / 60, seconds % 60) };
                    this.title.set_subtitle(&length);
                }
                glib::ControlFlow::Continue
            }
        ));
        // However the window closes (Leave Call, its close button, Ctrl+W, the main window replacing it), the call
        // is hung up: at once here, then the server is told.
        self.window.connect_close_request(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_| {
                this.closed.set(true);
                match this.parent.upgrade() {
                    Some(parent) => parent.hang_up(this.generation),
                    None => {
                        if let Some((call, _)) = this.tear_down() {
                            call.leave(false);
                        }
                    }
                }
                glib::Propagation::Proceed
            }
        ));
    }

    /// The media thread: microphone frames to the call, mixed speaker frames back, and the camera.
    fn start_media(self: &Rc<Self>, call: Arc<Call>, devices: (Option<String>, Option<String>, Option<String>)) {
        let (microphone_device, speakers_device, camera_device) = devices;
        let running = self.running.clone();
        let audio_call = call.clone();
        let (problem_tx, problem_rx) = async_channel::unbounded::<String>();
        let audio_problem = problem_tx.clone();
        std::thread::spawn(move || {
            let runtime = tasks::runtime();
            let microphone = vox_linux::media::microphone_from(std::env::var("VOX_NUBIS_MICROPHONE").ok().as_deref(), microphone_device.as_deref());
            let speaker = vox_linux::media::Speaker::start_on(std::env::var("VOX_NUBIS_SPEAKER").ok().as_deref(), speakers_device.as_deref());
            let (_capture, frames) = match microphone {
                Ok((running, frames)) => (Some(running), Some(frames)),
                Err(error) => {
                    let _ = audio_problem.send_blocking(format!("No microphone: {error}"));
                    (None, None)
                }
            };
            let mut speaker = match speaker {
                Ok(speaker) => Some(speaker),
                Err(error) => {
                    let _ = audio_problem.send_blocking(format!("No speakers: {error}"));
                    None
                }
            };
            while running.load(Ordering::Relaxed) {
                // The microphone sets the pace; without one, a 10 ms clock does.
                match &frames {
                    Some(frames) => match frames.recv_timeout(Duration::from_millis(50)) {
                        Ok(frame) => {
                            let _ = runtime.block_on(audio_call.push_microphone(&frame));
                        }
                        Err(_) => continue,
                    },
                    None => std::thread::sleep(Duration::from_millis(10)),
                }
                let played = runtime.block_on(audio_call.pull_speaker());
                if let Some(speaker) = speaker.as_mut() {
                    let _ = speaker.push(&played);
                }
            }
        });
        {
            let running = self.running.clone();
            let camera_on = self.camera_on.clone();
            let (own_tx, own_rx) = async_channel::bounded::<vox_linux::media::CameraFrame>(1);
            std::thread::spawn(move || {
                let runtime = tasks::runtime();
                let source = std::env::var("VOX_NUBIS_CAMERA").ok();
                // The camera runs only while it is on: turned off, its capture stops and its light goes out
                // (PRINCIPLES.md, 6).
                let mut capture: Option<(vox_linux::media::Running, std::sync::mpsc::Receiver<vox_linux::media::CameraFrame>)> = None;
                while running.load(Ordering::Relaxed) {
                    if !camera_on.load(Ordering::Relaxed) {
                        capture = None;
                        std::thread::sleep(Duration::from_millis(200));
                        continue;
                    }
                    if capture.is_none() {
                        match vox_linux::media::camera_from(source.as_deref(), camera_device.as_deref(), 640, 360) {
                            Ok(camera) => capture = Some(camera),
                            Err(error) => {
                                let _ = problem_tx.send_blocking(format!("No camera: {error}"));
                                return;
                            }
                        }
                    }
                    let Some((_, frames)) = &capture else { continue };
                    let Ok(frame) = frames.recv_timeout(Duration::from_millis(200)) else { continue };
                    if let Ok(picture) = vox_call::video::I420Frame::new(frame.width, frame.height, frame.data.clone()) {
                        let _ = runtime.block_on(call.push_camera(&picture));
                    }
                    let _ = own_tx.try_send(frame);
                }
            });
            let weak = Rc::downgrade(self);
            glib::spawn_future_local(async move {
                while let Ok(frame) = own_rx.recv().await {
                    let Some(this) = weak.upgrade() else { break };
                    // The camera's own picture is I420 already: drawn as received pictures are, without a second
                    // conversion where GTK takes YUV.
                    let (texture, rung) = this.video.i420_texture(vox_call::video::I420Frame { width: frame.width, height: frame.height, data: frame.data });
                    this.log_once(format!("video: own camera drawn with {}", rung.describe()));
                    this.own_tile.picture.set_paintable(Some(&texture));
                    // A picture still queued when the camera went off is not shown.
                    if this.camera_on.load(Ordering::Relaxed) {
                        this.own_tile.picture.set_visible(true);
                        this.own_tile.avatar.set_visible(false);
                    }
                }
            });
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Ok(problem) = problem_rx.recv().await {
                let Some(this) = weak.upgrade() else { break };
                // No camera after all: plain words in the window, the detail on the button, which turns off
                // rather than looking switched on.
                let no_camera = problem.starts_with("No camera");
                this.status.set_label(if no_camera { "No camera found" } else { &problem });
                if no_camera {
                    if let Some(camera) = this.camera_button.borrow().as_ref() {
                        camera.set_active(false);
                        camera.set_sensitive(false);
                        camera.set_tooltip_text(Some(&problem));
                    }
                }
            }
        });
    }

    /// Asks GNOME which screen or window to share (its own chooser), then sends it as the call's screen stream.
    fn start_screen_share(self: &Rc<Self>, button: &gtk::ToggleButton) {
        tasks::run(vox_linux::media::choose_screen(), glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            button,
            move |result| {
                let share = match result {
                    // Chosen after the window closed: dropped, which ends the portal's session.
                    Ok(_) if !this.open.get() => {
                        button.set_active(false);
                        return;
                    }
                    Ok(share) => share,
                    Err(error) => {
                        this.status.set_label(&format!("Screen sharing: {error}"));
                        button.set_active(false);
                        return;
                    }
                };
                let Some(call) = this.call.borrow().clone() else { return };
                let frames = match vox_linux::media::screen_frames(&share, 1280, 720) {
                    Ok(frames) => frames,
                    Err(error) => {
                        this.status.set_label(&format!("Screen sharing: {error}"));
                        button.set_active(false);
                        return;
                    }
                };
                call.set_screen_share(true);
                let flowing = Arc::new(AtomicBool::new(true));
                let running = flowing.clone();
                std::thread::spawn(move || {
                    let (_capture, frames) = frames;
                    let runtime = tasks::runtime();
                    while running.load(Ordering::Relaxed) {
                        let Ok(frame) = frames.recv_timeout(Duration::from_millis(200)) else { continue };
                        if let Ok(picture) = vox_call::video::I420Frame::new(frame.width, frame.height, frame.data) {
                            let _ = runtime.block_on(call.push_screen(&picture));
                        }
                    }
                });
                *this.screen.borrow_mut() = Some((share, flowing));
                this.status.set_label("Sharing your screen");
            }
        ));
    }

    fn stop_screen_share(&self) {
        if let Some((share, flowing)) = self.screen.borrow_mut().take() {
            flowing.store(false, Ordering::Relaxed);
            drop(share);
        }
        if let Some(call) = self.call.borrow().as_ref() {
            call.set_screen_share(false);
        }
        self.status.set_label("");
    }

    fn on_event(self: &Rc<Self>, event: CallEvent) {
        match event {
            CallEvent::Joined { session_id, .. } => {
                *self.own_session.borrow_mut() = session_id;
                self.status.set_label("");
                self.show_progress();
            }
            CallEvent::Reconnecting => {
                self.reconnecting.set(true);
                self.status.set_label("Reconnecting…");
                self.title.set_subtitle("Reconnecting");
            }
            CallEvent::Reconnected { .. } => {
                self.reconnecting.set(false);
                self.status.set_label("");
                self.show_progress();
            }
            CallEvent::Recording { status } => {
                self.recording.set_visible(recording_label(status).is_some());
                if let Some(label) = recording_label(status) {
                    self.recording.set_label(label);
                }
            }
            CallEvent::LiveTranscription(on) => {
                if self.transcription_button.is_active() != on {
                    self.transcription_button.set_active(on);
                }
            }
            CallEvent::Transcript { speaker, text, .. } => {
                if self.transcription_button.is_active() {
                    let tiles = self.tiles.borrow();
                    let name = match tiles.get(&speaker) {
                        Some(tile) => tile.name.label().to_string(),
                        None if *self.own_session.borrow() == speaker => "You".to_string(),
                        None => String::new(),
                    };
                    self.caption.set_label(&if name.is_empty() { text } else { format!("{name}: {text}") });
                    self.caption.set_visible(true);
                }
            }
            CallEvent::Participants(participants) => self.update_tiles(participants),
            CallEvent::Connected(_) => {
                self.status.set_label("");
                if self.connected_at.get().is_none() {
                    self.connected_at.set(Some(std::time::Instant::now()));
                }
            }
            CallEvent::Speaking(speaking) => {
                if speaking {
                    self.own_tile.frame.add_css_class("speaking");
                } else {
                    self.own_tile.frame.remove_css_class("speaking");
                }
            }
            CallEvent::RemoteSpeaking { session_id, speaking } => {
                if let Some(tile) = self.tiles.borrow().get(&session_id) {
                    if speaking {
                        tile.frame.add_css_class("speaking");
                    } else {
                        tile.frame.remove_css_class("speaking");
                    }
                }
            }
            CallEvent::Reaction { from, emoji } => {
                let name = self.tiles.borrow().get(&from).map(|tile| tile.name.label().to_string()).unwrap_or_default();
                self.status.set_label(&format!("{name} {emoji}"));
            }
            CallEvent::ForceMuted => {
                self.status.set_label("A moderator muted you");
                // The button shows it; unmuting stays the person's choice.
                self.mute_button.set_active(true);
            }
            CallEvent::VideoFrame { key, frame } => self.show_frame(&key, frame),
            CallEvent::VideoCodecs(plan) => {
                let names = |codecs: &[vox_call::codecs::VideoCodec]| codecs.iter().map(|codec| codec.name()).collect::<Vec<_>>().join(", ");
                let line = format!("offered: sending {}; receiving {}; through the HPB {}", names(&plan.send), names(&plan.receive), names(&plan.publish));
                self.log_once(format!("video: {line}"));
                note_call_video(" offered".into(), line);
            }
            CallEvent::VideoStream { key, sending, codec, coder, hardware } => {
                let rung = if hardware { "hardware" } else { "software" };
                let line = if sending {
                    format!("sending {codec} to {} ({}), encoded by {coder} ({rung})", key.session, key.room_type)
                } else {
                    format!("receiving {codec} from {} ({}), decoded by {coder} ({rung})", key.session, key.room_type)
                };
                self.log_once(format!("video: {line}"));
                note_call_video(format!("{} {} {}", key.session, key.room_type, if sending { "sending" } else { "receiving" }), line);
            }
            CallEvent::SwitchTo { token } => {
                if let Some(window) = self.parent.upgrade() {
                    crate::breakout_rooms::switch_call(&window, &self.token, &token);
                }
            }
            // This client's own leave ends it as "left": the window is gone already.
            CallEvent::Ended { reason } if reason == "left" => {}
            CallEvent::Ended { reason } => {
                if let Some(parent) = self.parent.upgrade() {
                    parent.call_ended(self.generation);
                }
                self.ended(&ended_label(&reason));
            }
            CallEvent::Warning(warning) => eprintln!("call: {warning}"),
            _ => {}
        }
    }

    /// The call ended without this client leaving: the window says why for a moment, then goes (and with it the
    /// call's media and objects, which leave the conversation's session).
    pub fn ended(self: &Rc<Self>, why: &str) {
        self.status.set_label(why);
        self.title.set_subtitle("Ended");
        self.running.store(false, Ordering::Relaxed);
        glib::timeout_add_seconds_local_once(2, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move || this.close_window()
        ));
    }

    /// Two in the call (one other tile): the other fills the window and one's own tile is small in a corner, as video
    /// calls show it. More: everyone in the grid, one's own first.
    fn arrange(&self) {
        let others = self.tiles.borrow().len();
        let frame = &self.own_tile.frame;
        let in_corner = frame.parent().is_some_and(|parent| parent == self.corner.clone().upcast::<gtk::Widget>());
        if others == 1 && !in_corner {
            if let Some(child) = frame.parent() {
                self.grid.remove(&child);
            }
            if frame.parent().is_some() {
                frame.unparent();
            }
            frame.set_size_request(240, 150);
            frame.add_css_class("call-corner-tile");
            self.corner.append(frame);
        } else if others != 1 && in_corner {
            self.corner.remove(frame);
            frame.set_size_request(-1, -1);
            frame.remove_css_class("call-corner-tile");
            self.grid.insert(frame, 0);
        }
        // As many to a line as fill the window evenly: one alone, two side by side, then two, three or four across.
        let in_grid = if others == 1 { 1 } else { others + 1 } as u32;
        let across = match in_grid {
            0 | 1 => 1,
            2..=4 => 2,
            5..=9 => 3,
            _ => 4,
        };
        self.grid.set_min_children_per_line(across);
        self.grid.set_max_children_per_line(across);
    }

    fn update_tiles(self: &Rc<Self>, participants: Vec<Participant>) {
        let mut tiles = self.tiles.borrow_mut();
        let present: Vec<String> = participants.iter().map(|participant| participant.session_id.clone()).collect();
        let gone: Vec<String> = tiles.keys().filter(|key| !present.contains(&key.trim_start_matches("screen:").to_string())).cloned().collect();
        for session in gone {
            if let Some(tile) = tiles.remove(&session) {
                if let Some(child) = tile.frame.parent() {
                    self.grid.remove(&child);
                }
            }
        }
        for participant in participants {
            let name = participant.state.nick.clone().filter(|nick| !nick.is_empty()).unwrap_or_else(|| participant.user_id.clone());
            let tile = tiles.entry(participant.session_id.clone()).or_insert_with(|| {
                let tile = tile(&name, &name);
                self.grid.append(&tile.frame);
                tile
            });
            tile.name.set_label(&name);
            tile.avatar.set_text(Some(&name));
            tile.muted.set_visible(!participant.microphone_on());
            tile.hand.set_visible(participant.state.hand_raised);
            tile.camera_on.set(participant.camera_on());
            if !participant.camera_on() {
                tile.picture.set_visible(false);
                tile.avatar.set_visible(true);
            }
            // Muted, they do not speak, whatever the last word was.
            if !participant.microphone_on() {
                tile.frame.remove_css_class("speaking");
            }
        }
        drop(tiles);
        self.arrange();
        self.show_progress();
    }

    /// The subtitle before the call's length counts (from the first connection): in the call, and alone in it or
    /// connecting to the others. One state, said once: the status line stays for what happens in the call.
    fn show_progress(&self) {
        if self.connected_at.get().is_some() || self.own_session.borrow().is_empty() {
            return;
        }
        self.title.set_subtitle(if self.tiles.borrow().is_empty() { "Waiting for Others" } else { "Connecting" });
    }

    /// Logs a line at info level (`G_MESSAGES_DEBUG=vox-nubis`), once per call.
    fn log_once(&self, line: String) {
        if self.logged.borrow_mut().insert(line.clone()) {
            glib::g_info!("vox-nubis", "{line}");
        }
    }

    fn show_frame(self: &Rc<Self>, key: &PeerKey, frame: vox_call::video::Picture) {
        // At most 20 pictures a second per tile: each picture drawn costs a frame of the window's, and on the
        // CPU rung a conversion, for little the eye gains past that.
        let now = std::time::Instant::now();
        let due = self.last_frame.borrow().get(&key.session).is_none_or(|last| now.duration_since(*last) >= Duration::from_millis(50));
        if !due {
            return;
        }
        self.last_frame.borrow_mut().insert(key.session.clone(), now);
        // A screen share gets a tile of its own, beside the person's.
        let tile_key = if key.room_type == "screen" { format!("screen:{}", key.session) } else { key.session.clone() };
        if key.room_type == "screen" && !self.tiles.borrow().contains_key(&tile_key) {
            let owner = self.tiles.borrow().get(&key.session).map(|tile| tile.name.label().to_string()).unwrap_or_default();
            let screen = tile(&format!("{owner}'s screen"), &owner);
            self.grid.append(&screen.frame);
            self.tiles.borrow_mut().insert(tile_key.clone(), screen);
            self.arrange();
        }
        let tiles = self.tiles.borrow();
        let Some(tile) = tiles.get(&tile_key) else { return };
        if !tile.camera_on.get() {
            return;
        }
        let Some((texture, rung)) = self.video.texture(frame) else { return };
        tile.picture.set_paintable(Some(&texture));
        drop(tiles);
        self.log_once(format!("video: received pictures drawn with {}", rung.describe()));
        let tiles = self.tiles.borrow();
        let Some(tile) = tiles.get(&tile_key) else { return };
        tile.picture.set_visible(true);
        tile.avatar.set_visible(false);
    }
}
