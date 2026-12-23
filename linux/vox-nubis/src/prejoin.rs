//! The sheet before joining a call (DESIGN.md, "The call window"; `vox_core::call_basics`): over the call's window
//! when the person starts or joins a call, and where the server asks for the recording's consent. It shows the
//! camera's picture while the camera is on and the microphone's level, offers the devices and joining muted or with
//! the camera off, and says where the call may be recorded. Join is the default: Enter joins.
//!
//! The camera and the microphone run only while the sheet is open (the camera only while it is on), and stop before
//! the call opens its own. The devices chosen are the settings Preferences and the call's menus share, so they hold
//! for the next call; joining muted and the camera are this call's alone.

use crate::tasks;
use adw::prelude::*;
use gtk::glib;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use vox_core::call_basics::{self, JoinChoices};
use vox_linux::media::DeviceKind;
use vox_linux::store::Store;
use vox_core::i18n::tr;

/// The preview's size: 16:9, as the camera is asked for.
const PREVIEW_WIDTH: i32 = 352;
const PREVIEW_HEIGHT: i32 = 198;

/// The microphone's level, in dBFS, from the bar's empty end to its full one.
const LEVEL_FLOOR_DBFS: f32 = -60.0;

/// The sheet: its dialog, and the preview's media while it is open.
pub struct Prejoin {
    dialog: adw::Dialog,
    /// The preview's camera and microphone run while this is set.
    running: Arc<AtomicBool>,
    camera_on: Arc<AtomicBool>,
    /// The devices chosen in the sheet (`None`: the system's default), and how often each changed, so its thread
    /// opens it again.
    microphone: Arc<Mutex<Option<String>>>,
    camera: Arc<Mutex<Option<String>>>,
    microphone_changes: Arc<AtomicU64>,
    camera_changes: Arc<AtomicU64>,
    speakers: RefCell<Option<String>>,
    muted: gtk::ToggleButton,
    camera_button: gtk::ToggleButton,
    /// The choice was made (Join) or the sheet was closed: only the first counts.
    decided: Cell<bool>,
}

impl Prejoin {
    /// Shows the sheet over `parent` for a call in `conversation` (its name), with the camera on for a video call;
    /// `consent`: the server asks for the recording's consent. `done` gets the choices on Join, or `None` when the
    /// sheet is closed without joining (Escape, its close button).
    /// One's own picture follows `own` (the call's own tile's, which may still be loading).
    pub fn show(parent: &adw::Window, store: &Store, conversation: &str, own: &adw::Avatar, video: bool, consent: bool, done: impl Fn(Option<JoinChoices>) + 'static) -> Rc<Self> {
        let settings = store.settings();
        let chosen = |name: &str| (!name.is_empty()).then(|| name.to_string());
        let initial = JoinChoices::new(video, chosen(&settings.microphone), chosen(&settings.speakers), chosen(&settings.camera));
        // Translators: the title of the sheet before joining a call, with the microphone, speakers and camera.
        let dialog = adw::Dialog::builder().title(tr("Join Call")).content_width(440).build();
        let this = Rc::new(Prejoin {
            dialog: dialog.clone(),
            running: Arc::new(AtomicBool::new(true)),
            camera_on: Arc::new(AtomicBool::new(initial.camera)),
            microphone: Arc::new(Mutex::new(initial.microphone.clone())),
            camera: Arc::new(Mutex::new(initial.camera_device.clone())),
            microphone_changes: Arc::new(AtomicU64::new(0)),
            camera_changes: Arc::new(AtomicU64::new(0)),
            speakers: RefCell::new(initial.speakers.clone()),
            // A click on them keeps the focus on Join, so Enter still joins after them.
            // Translators: the tooltip of the microphone's button: Mute turns the microphone off, Unmute on.
            muted: gtk::ToggleButton::builder().icon_name("audio-input-microphone-symbolic").tooltip_text(tr("Mute")).focus_on_click(false).css_classes(["circular", "osd"]).build(),
            camera_button: gtk::ToggleButton::builder().active(initial.camera).focus_on_click(false).css_classes(["circular", "osd"]).build(),
            decided: Cell::new(false),
        });

        // The preview: one's own picture, and the camera's over it while it is on; the microphone and the camera's
        // buttons at its foot, as in the call.
        let avatar = adw::Avatar::new(96, own.text().as_deref(), true);
        own.bind_property("custom-image", &avatar, "custom-image").sync_create().build();
        avatar.set_halign(gtk::Align::Center);
        avatar.set_valign(gtk::Align::Center);
        let picture = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).can_shrink(true).visible(false).build();
        let overlay = gtk::Overlay::builder().child(&avatar).build();
        overlay.add_overlay(&picture);
        let buttons = gtk::Box::builder().spacing(12).halign(gtk::Align::Center).valign(gtk::Align::End).margin_bottom(10).build();
        for button in [&this.muted, &this.camera_button] {
            button.set_size_request(42, 42);
            buttons.append(button);
        }
        overlay.add_overlay(&buttons);
        // Why the camera's picture is not there, when it did not start or stopped (the call's window says the same).
        let problem = gtk::Label::builder().wrap(true).justify(gtk::Justification::Center).css_classes(["caption"]).visible(false).build();
        let frame = gtk::Box::builder().css_classes(["call-tile"]).width_request(PREVIEW_WIDTH).height_request(PREVIEW_HEIGHT).halign(gtk::Align::Center).build();
        frame.set_overflow(gtk::Overflow::Hidden);
        overlay.set_hexpand(true);
        frame.append(&overlay);
        this.show_camera_state(&picture, &avatar);
        this.muted.connect_toggled(|button| {
            let muted = button.is_active();
            button.set_icon_name(if muted { "vox-microphone-off-symbolic" } else { "audio-input-microphone-symbolic" });
            button.set_tooltip_text(Some(if muted { tr("Unmute") } else { tr("Mute") }));
        });
        this.camera_button.connect_toggled(glib::clone!(
            #[weak(rename_to = this)]
            this,
            #[weak]
            picture,
            #[weak]
            avatar,
            #[weak]
            problem,
            move |button| {
                this.camera_on.store(button.is_active(), Ordering::Relaxed);
                this.show_camera_state(&picture, &avatar);
                // Turned off, or on to try again: what went wrong before is not shown.
                problem.set_visible(false);
            }
        ));

        // The microphone's level, under the preview.
        // Translators: the tooltip of the bar that shows how loud the microphone hears.
        let level = gtk::LevelBar::builder().min_value(0.0).max_value(1.0).hexpand(true).valign(gtk::Align::Center).tooltip_text(tr("Microphone Level")).build();
        // The bar's own colours mark a "low" and a "high" share; a level is one colour, the accent's.
        for offset in ["low", "high", "full"] {
            level.remove_offset_value(Some(offset));
        }
        let level_row = gtk::Box::builder().spacing(8).margin_start(6).margin_end(6).build();
        level_row.append(&gtk::Image::from_icon_name("audio-input-microphone-symbolic"));
        level_row.append(&level);

        // The devices, as Preferences and the call's menus have them; filled once they are read.
        let devices = adw::PreferencesGroup::new();
        let microphone_row = adw::ComboRow::builder().title(tr("Microphone")).build();
        let speakers_row = adw::ComboRow::builder().title(tr("Speakers")).build();
        let camera_row = adw::ComboRow::builder().title(tr("Camera")).build();
        for row in [&microphone_row, &speakers_row, &camera_row] {
            devices.add(row);
        }

        // Join, the default: Enter joins. Where the call may be recorded, a line says so and the button agrees.
        let join = gtk::Button::builder().label(call_basics::join_label(consent)).halign(gtk::Align::Center).css_classes(["pill", "suggested-action"]).build();
        this.list_devices(store, [microphone_row, speakers_row, camera_row], &join);
        // Spaced so the whole sheet, the consent line included, fits over the call window at its first size (900 by 620).
        let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).margin_start(18).margin_end(18).margin_top(6).margin_bottom(18).build();
        content.append(&frame);
        content.append(&problem);
        content.append(&level_row);
        content.append(&devices);
        if consent {
            content.append(&gtk::Label::builder().label(tr(call_basics::RECORDING_LINE)).wrap(true).justify(gtk::Justification::Center).build());
        }
        content.append(&join);
        let header = adw::HeaderBar::builder().title_widget(&adw::WindowTitle::new(tr("Join Call"), conversation)).build();
        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.set_content(Some(&gtk::ScrolledWindow::builder().child(&content).hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).build()));
        dialog.set_child(Some(&view));
        dialog.set_default_widget(Some(&join));
        dialog.set_focus(Some(&join));

        let done = Rc::new(done);
        join.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            this,
            #[strong]
            done,
            move |_| {
                if this.decided.replace(true) {
                    return;
                }
                this.stop();
                let choices = this.choices();
                this.dialog.close();
                done(Some(choices));
            }
        ));
        dialog.connect_closed(glib::clone!(
            #[weak(rename_to = this)]
            this,
            #[strong]
            done,
            move |_| {
                this.stop();
                if !this.decided.replace(true) {
                    done(None);
                }
            }
        ));
        this.start_media(&picture, &avatar, &level, &problem);
        dialog.present(Some(parent));
        this
    }

    /// What the person chose.
    fn choices(&self) -> JoinChoices {
        JoinChoices {
            muted: self.muted.is_active(),
            camera: self.camera_button.is_active(),
            microphone: self.microphone.lock().ok().and_then(|device| device.clone()),
            speakers: self.speakers.borrow().clone(),
            camera_device: self.camera.lock().ok().and_then(|device| device.clone()),
        }
    }

    /// Stops the preview's camera and microphone (their threads let them go within a fifth of a second).
    pub fn stop(&self) {
        self.running.store(false, Ordering::Relaxed);
    }

    /// Closes the sheet without joining (the call's window closed under it).
    pub fn close(&self) {
        self.stop();
        self.decided.set(true);
        self.dialog.close();
    }

    /// The camera's button, and the picture or the avatar, for whether the camera is on.
    fn show_camera_state(&self, picture: &gtk::Picture, avatar: &adw::Avatar) {
        let on = self.camera_button.is_active();
        self.camera_button.set_icon_name(if on { "camera-video-symbolic" } else { "vox-camera-off-symbolic" });
        self.camera_button.set_tooltip_text(Some(if on { tr("Turn Camera Off") } else { tr("Turn Camera On") }));
        if !on {
            picture.set_visible(false);
            avatar.set_visible(true);
        }
    }

    /// Reads the devices off the window's thread into the rows: "System Default", then each by name, the chosen one
    /// selected. A choice is kept in the settings at once, and the preview switches to it. The focus goes back to
    /// `join` after a choice, so Enter joins rather than opening the row again.
    fn list_devices(self: &Rc<Self>, store: &Store, rows: [adw::ComboRow; 3], join: &gtk::Button) {
        let store = store.clone();
        tasks::run(
            async {
                tokio::task::spawn_blocking(|| [DeviceKind::Microphone, DeviceKind::Speakers, DeviceKind::Camera].map(|kind| vox_linux::media::devices(kind).into_iter().map(|device| device.name).collect::<Vec<_>>()))
                    .await
                    .unwrap_or_default()
            },
            glib::clone!(
                #[weak(rename_to = this)]
                self,
                #[weak]
                join,
                move |lists: [Vec<String>; 3]| {
                    let settings = store.settings();
                    let kinds = [DeviceKind::Microphone, DeviceKind::Speakers, DeviceKind::Camera];
                    for ((row, names), kind) in rows.into_iter().zip(lists).zip(kinds) {
                        let mut seen = std::collections::HashSet::new();
                        // Translators: the first choice of a microphone, speakers or camera: whichever the system
                        // uses.
                        let names: Vec<String> = std::iter::once(tr("System Default").to_string()).chain(names.into_iter().filter(|name| seen.insert(name.clone()))).collect();
                        let labels: Vec<&str> = names.iter().map(String::as_str).collect();
                        row.set_model(Some(&gtk::StringList::new(&labels)));
                        let current = match kind {
                            DeviceKind::Microphone => settings.microphone.clone(),
                            DeviceKind::Speakers => settings.speakers.clone(),
                            DeviceKind::Camera => settings.camera.clone(),
                        };
                        row.set_selected(names.iter().skip(1).position(|name| *name == current).map_or(0, |index| index + 1) as u32);
                        let store = store.clone();
                        row.connect_selected_notify(glib::clone!(
                            #[weak]
                            this,
                            #[weak]
                            join,
                            move |row| {
                                let device = if row.selected() == 0 { None } else { names.get(row.selected() as usize).cloned() };
                                let mut settings = store.settings();
                                let kept = device.clone().unwrap_or_default();
                                match kind {
                                    DeviceKind::Microphone => {
                                        settings.microphone = kept;
                                        if let Ok(mut microphone) = this.microphone.lock() {
                                            *microphone = device;
                                        }
                                        this.microphone_changes.fetch_add(1, Ordering::Relaxed);
                                    }
                                    DeviceKind::Speakers => {
                                        settings.speakers = kept;
                                        *this.speakers.borrow_mut() = device;
                                    }
                                    DeviceKind::Camera => {
                                        settings.camera = kept;
                                        if let Ok(mut camera) = this.camera.lock() {
                                            *camera = device;
                                        }
                                        this.camera_changes.fetch_add(1, Ordering::Relaxed);
                                    }
                                }
                                let _ = store.save_settings(&settings);
                                // The list's popover gives the focus back to its row as it closes, after this.
                                glib::idle_add_local_once(glib::clone!(
                                    #[weak(rename_to = dialog)]
                                    this.dialog,
                                    #[weak]
                                    join,
                                    move || {
                                        dialog.set_focus(Some(&join));
                                    }
                                ));
                            }
                        ));
                    }
                }
            ),
        );
    }

    /// The preview's microphone (its level, about twenty times a second) and camera, each on a thread of its own,
    /// until the sheet goes.
    fn start_media(self: &Rc<Self>, picture: &gtk::Picture, avatar: &adw::Avatar, level: &gtk::LevelBar, problem: &gtk::Label) {
        let (level_tx, level_rx) = async_channel::bounded::<f32>(4);
        {
            let (running, device, changes) = (self.running.clone(), self.microphone.clone(), self.microphone_changes.clone());
            std::thread::spawn(move || {
                let source = std::env::var("VOX_NUBIS_MICROPHONE").ok();
                let mut opened: Option<u64> = None;
                let mut microphone = None;
                let mut loudest = f32::MIN;
                let mut frames = 0;
                while running.load(Ordering::Relaxed) {
                    let wanted = changes.load(Ordering::Relaxed);
                    if opened != Some(wanted) {
                        drop(microphone.take());
                        opened = Some(wanted);
                        let chosen = device.lock().ok().and_then(|device| device.clone());
                        microphone = vox_linux::media::microphone_from(source.as_deref(), chosen.as_deref()).ok();
                    }
                    let Some((_, samples)) = &microphone else {
                        std::thread::sleep(Duration::from_millis(200));
                        continue;
                    };
                    let Ok(frame) = samples.recv_timeout(Duration::from_millis(200)) else { continue };
                    loudest = loudest.max(vox_call::audio::level_dbfs(&frame));
                    frames += 1;
                    if frames >= 5 {
                        let _ = level_tx.try_send(loudest);
                        (loudest, frames) = (f32::MIN, 0);
                    }
                }
            });
        }
        glib::spawn_future_local(glib::clone!(
            #[weak]
            level,
            async move {
                while let Ok(dbfs) = level_rx.recv().await {
                    level.set_value(f64::from(((dbfs - LEVEL_FLOOR_DBFS) / -LEVEL_FLOOR_DBFS).clamp(0.0, 1.0)));
                }
            }
        ));
        let (frame_tx, frame_rx) = async_channel::bounded::<vox_linux::media::CameraFrame>(1);
        let (problem_tx, problem_rx) = async_channel::unbounded::<&'static str>();
        {
            let (running, camera_on, device, changes) = (self.running.clone(), self.camera_on.clone(), self.camera.clone(), self.camera_changes.clone());
            std::thread::spawn(move || {
                let runtime = tasks::runtime();
                let source = std::env::var("VOX_NUBIS_CAMERA").ok();
                let mut capture: Option<(vox_linux::media::Running, std::sync::mpsc::Receiver<vox_linux::media::CameraFrame>)> = None;
                let mut opened = changes.load(Ordering::Relaxed);
                let mut last_picture = std::time::Instant::now();
                // A camera that did not start or stopped is tried again only once it is turned off and on, or
                // another is chosen; the sheet says why meanwhile, and the log has the reason.
                let mut failed = false;
                let give_up = |error: vox_linux::media::MediaError, chosen: Option<&str>| {
                    eprintln!("vox-nubis: preview: camera: {}: {error}", chosen.unwrap_or("the system's default"));
                    let _ = problem_tx.send_blocking(crate::call_window::camera_problem(&error));
                };
                while running.load(Ordering::Relaxed) {
                    if !camera_on.load(Ordering::Relaxed) {
                        capture = None;
                        failed = false;
                        std::thread::sleep(Duration::from_millis(200));
                        continue;
                    }
                    let wanted = changes.load(Ordering::Relaxed);
                    if wanted != opened {
                        capture = None;
                        opened = wanted;
                        failed = false;
                    }
                    if failed {
                        std::thread::sleep(Duration::from_millis(200));
                        continue;
                    }
                    if capture.is_none() {
                        let chosen = device.lock().ok().and_then(|device| device.clone());
                        // In a Flatpak the camera comes through the Camera portal, which asks the person once: here,
                        // before joining, rather than in the call.
                        let remote = match source.is_none() && vox_linux::media::camera_through_portal() {
                            true => runtime.block_on(vox_linux::media::camera_portal()).map(Some),
                            false => Ok(None),
                        };
                        match remote.and_then(|remote| vox_linux::media::camera_from(source.as_deref(), chosen.as_deref(), remote, 640, 360)) {
                            Ok(camera) => {
                                capture = Some(camera);
                                last_picture = std::time::Instant::now();
                            }
                            Err(error) => {
                                give_up(error, chosen.as_deref());
                                failed = true;
                                continue;
                            }
                        }
                    }
                    let Some((camera, frames)) = &capture else { continue };
                    if let Some(trouble) = camera.trouble().or_else(|| vox_linux::media::stalled(last_picture)) {
                        // Said first: a camera that went away may take its time to stop.
                        give_up(trouble, device.lock().ok().and_then(|device| device.clone()).as_deref());
                        if let Some((camera, _)) = capture.take() {
                            std::thread::spawn(move || drop(camera));
                        }
                        failed = true;
                        continue;
                    }
                    if let Ok(frame) = frames.recv_timeout(Duration::from_millis(200)) {
                        last_picture = std::time::Instant::now();
                        let _ = frame_tx.try_send(frame);
                    }
                }
            });
        }
        glib::spawn_future_local(glib::clone!(
            #[weak]
            problem,
            async move {
                while let Ok(text) = problem_rx.recv().await {
                    problem.set_label(text);
                    problem.set_visible(true);
                }
            }
        ));
        let video = crate::video::VideoDisplay::new(&gtk::prelude::WidgetExt::display(picture));
        let camera_on = self.camera_on.clone();
        glib::spawn_future_local(glib::clone!(
            #[weak]
            picture,
            #[weak]
            avatar,
            #[weak]
            problem,
            async move {
                while let Ok(frame) = frame_rx.recv().await {
                    let (texture, _) = video.i420_texture(vox_call::video::I420Frame { width: frame.width, height: frame.height, data: frame.data });
                    picture.set_paintable(Some(&texture));
                    // A picture still queued when the camera went off is not shown.
                    if camera_on.load(Ordering::Relaxed) {
                        picture.set_visible(true);
                        avatar.set_visible(false);
                        problem.set_visible(false);
                    }
                }
            }
        ));
    }
}
