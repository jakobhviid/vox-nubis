//! Videos and sound files played in the window (DESIGN.md, "The video player"; ARCHITECTURE.md, "Playing videos"): a
//! window of their own, streamed from the server as they play (`vox_linux::player`), with play and pause, the
//! timeline, the volume and full screen, from the mouse and the keyboard. A codec the system lacks is said in words,
//! with Open With… and Save As beside it, never the browser.

use crate::conversation::ConversationView;
use crate::tasks;
use crate::video::YuvUpload;
use adw::prelude::*;
use gtk::glib::translate::ToGlibPtr;
use gtk::{gdk, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use vox_core::i18n::{fill, tr};
use vox_core::playing::{clock, way, CannotPlay, Container, Way};
use vox_core::talk_api::rich::FileRef;
use vox_linux::player::{Failure, Frame, FrameFormat, Missing, Pictures, Player, Source, Status};

/// Whether a file plays in the window: a video, or a sound file (a voice message plays in its bubble).
pub fn plays(file: &FileRef) -> bool {
    vox_core::playing::playable(file).is_some()
}

thread_local! {
    /// The volume chosen last, for the next video in this run.
    static VOLUME: Cell<f64> = const { Cell::new(1.0) };
    static MUTED: Cell<bool> = const { Cell::new(false) };
}

/// The player's parts that change.
struct Shown {
    window: adw::Window,
    toolbar: adw::ToolbarView,
    picture: gtk::Picture,
    /// Around the picture, at the aspect it is shown at (its pixels are not always square).
    frame: gtk::AspectFrame,
    spinner: adw::Spinner,
    stage: gtk::Overlay,
    problem: adw::StatusPage,
    /// Under the problem: Install… where the system can, and Open With….
    problem_actions: gtk::Box,
    banner: adw::Banner,
    controls: gtk::Revealer,
    play: gtk::Button,
    position: gtk::Label,
    length: gtk::Label,
    timeline: gtk::Scale,
    volume: gtk::Scale,
    mute: gtk::ToggleButton,
    volume_button: gtk::MenuButton,
    fullscreen: gtk::Button,
    player: RefCell<Option<Player>>,
    duration: Cell<Option<Duration>>,
    /// The timeline is being dragged: the player's position does not move it.
    dragging: Cell<bool>,
    /// The last time the pointer moved or a key was pressed, to hide the controls a while after.
    stirred: Cell<std::time::Instant>,
    /// GTK takes YUV textures here (4.20 and newer).
    yuv: Option<YuvUpload>,
    audio_only: bool,
    over_controls: Cell<bool>,
    /// The parts missing for one of its streams, to install.
    missing: RefCell<Vec<Missing>>,
}

/// Opens a video or sound file in the player.
pub fn show(view: &Rc<ConversationView>, file: &FileRef) {
    let parent = view.widget().root().and_downcast::<gtk::Window>();
    let audio_only = file.is_audio();
    let (width, height) = match (&parent, audio_only) {
        (_, true) => (460, 300),
        (Some(window), false) => ((window.width() - 80).max(480), (window.height() - 80).max(360)),
        (None, false) => (900, 640),
    };

    let picture = gtk::Picture::builder().content_fit(gtk::ContentFit::Fill).can_shrink(true).build();
    let frame = gtk::AspectFrame::builder().child(&picture).ratio(16.0 / 9.0).obey_child(false).hexpand(true).vexpand(true).build();
    let spinner = adw::Spinner::builder().width_request(32).height_request(32).halign(gtk::Align::Center).valign(gtk::Align::Center).build();
    let problem = adw::StatusPage::builder().visible(false).css_classes(["compact"]).build();
    let stage = gtk::Overlay::builder().child(&frame).css_classes(if audio_only { vec!["audio-stage"] } else { vec!["video-stage"] }).build();
    if audio_only {
        let icon = gtk::Image::builder().icon_name("audio-x-generic-symbolic").pixel_size(96).halign(gtk::Align::Center).valign(gtk::Align::Center).css_classes(["dim-label"]).build();
        stage.add_overlay(&icon);
    }
    stage.add_overlay(&spinner);
    stage.add_overlay(&problem);

    // Translators: the player's buttons and their tooltips.
    let play = gtk::Button::builder().icon_name("media-playback-start-symbolic").tooltip_text(tr("Play")).css_classes(["flat", "circular"]).sensitive(false).build();
    let position = gtk::Label::builder().label("0:00").css_classes(["numeric", "caption"]).build();
    let length = gtk::Label::builder().label("0:00").css_classes(["numeric", "caption", "dim-label"]).build();
    let timeline = gtk::Scale::builder().orientation(gtk::Orientation::Horizontal).hexpand(true).sensitive(false).draw_value(false).build();
    timeline.set_range(0.0, 1.0);
    timeline.set_increments(5.0, 30.0);
    // Translators: what a screen reader says for the player's timeline.
    timeline.update_property(&[gtk::accessible::Property::Label(tr("Position"))]);
    let volume = gtk::Scale::builder().orientation(gtk::Orientation::Horizontal).width_request(160).draw_value(false).build();
    volume.set_range(0.0, 1.0);
    volume.set_increments(0.05, 0.2);
    volume.set_value(VOLUME.with(Cell::get));
    volume.update_property(&[gtk::accessible::Property::Label(tr("Volume"))]);
    let mute = gtk::ToggleButton::builder().icon_name("audio-volume-muted-symbolic").tooltip_text(tr("Mute")).css_classes(["flat"]).active(MUTED.with(Cell::get)).build();
    let volume_box = gtk::Box::builder().spacing(6).margin_start(6).margin_end(6).margin_top(6).margin_bottom(6).build();
    volume_box.append(&mute);
    volume_box.append(&volume);
    let volume_button = gtk::MenuButton::builder().icon_name(volume_icon(volume.value(), mute.is_active())).tooltip_text(tr("Volume")).css_classes(["flat", "circular"]).direction(gtk::ArrowType::Up).popover(&gtk::Popover::builder().child(&volume_box).build()).build();
    let fullscreen = gtk::Button::builder().icon_name("view-fullscreen-symbolic").tooltip_text(tr("Full Screen")).css_classes(["flat", "circular"]).visible(!audio_only).build();
    let bar = gtk::Box::builder().spacing(6).css_classes(["toolbar", "player-controls"]).build();
    bar.append(&play);
    bar.append(&position);
    bar.append(&timeline);
    bar.append(&length);
    bar.append(&volume_button);
    bar.append(&fullscreen);
    let controls = gtk::Revealer::builder().child(&bar).reveal_child(true).transition_type(gtk::RevealerTransitionType::Crossfade).valign(gtk::Align::End).build();
    if audio_only {
        bar.set_margin_start(6);
        bar.set_margin_end(6);
    } else {
        bar.add_css_class("osd");
        controls.set_margin_start(12);
        controls.set_margin_end(12);
        controls.set_margin_bottom(12);
        controls.set_halign(gtk::Align::Fill);
        stage.add_overlay(&controls);
    }

    let banner = adw::Banner::new("");
    let title = adw::WindowTitle::new(&file.name, &file.size.map(crate::util::file_size).unwrap_or_default());
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&title));
    let save = gtk::Button::builder().icon_name("document-save-symbolic").tooltip_text(tr("Save As…")).build();
    let open_with = gtk::Button::builder().icon_name("document-open-symbolic").tooltip_text(tr("Open With…")).build();
    header.pack_start(&save);
    header.pack_start(&open_with);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.add_top_bar(&banner);
    toolbar.set_content(Some(&stage));
    if audio_only {
        toolbar.add_bottom_bar(&controls);
    }
    let window = adw::Window::builder().title(&file.name).default_width(width).default_height(height).content(&toolbar).modal(true).destroy_with_parent(true).build();
    window.set_transient_for(parent.as_ref());

    let problem_actions = gtk::Box::builder().spacing(12).halign(gtk::Align::Center).build();
    let elsewhere = gtk::Button::builder().label(tr("Open With…")).css_classes(["pill"]).build();
    {
        let (view, file) = (view.clone(), file.clone());
        elsewhere.connect_clicked(move |_| crate::message::open_with(&view, &file));
    }
    problem_actions.append(&elsewhere);
    problem.set_child(Some(&problem_actions));
    let shown = Rc::new(Shown {
        window: window.clone(),
        toolbar,
        picture,
        frame,
        spinner,
        stage,
        problem,
        problem_actions,
        banner,
        controls,
        play,
        position,
        length,
        timeline,
        volume,
        mute,
        volume_button,
        fullscreen,
        player: RefCell::new(None),
        duration: Cell::new(None),
        dragging: Cell::new(false),
        stirred: Cell::new(std::time::Instant::now()),
        yuv: if std::env::var("VOX_NUBIS_VIDEO").is_ok_and(|value| value == "cpu") { None } else { YuvUpload::find() },
        audio_only,
        over_controls: Cell::new(false),
        missing: RefCell::new(Vec::new()),
    });

    {
        let (view, file) = (view.clone(), file.clone());
        save.connect_clicked(move |_| crate::viewer::save_as(&view, &file));
    }
    {
        let (view, file) = (view.clone(), file.clone());
        open_with.connect_clicked(move |_| crate::message::open_with(&view, &file));
    }
    connect_controls(&shown);
    connect_keys(&shown);
    start(view, file, &shown);
    // The window holds the player's parts until it closes (everything else holds them weakly).
    let held = RefCell::new(Some(shown.clone()));
    window.connect_close_request(move |_| {
        if let Some(shown) = held.take() {
            shown.player.borrow_mut().take();
        }
        glib::Propagation::Proceed
    });
    window.present();
}

fn volume_icon(volume: f64, muted: bool) -> &'static str {
    match volume {
        _ if muted || volume <= 0.0 => "audio-volume-muted-symbolic",
        volume if volume < 0.34 => "audio-volume-low-symbolic",
        volume if volume < 0.67 => "audio-volume-medium-symbolic",
        _ => "audio-volume-high-symbolic",
    }
}

fn connect_controls(shown: &Rc<Shown>) {
    shown.play.connect_clicked(glib::clone!(
        #[weak]
        shown,
        move |_| toggle(&shown)
    ));
    shown.fullscreen.connect_clicked(glib::clone!(
        #[weak]
        shown,
        move |_| toggle_fullscreen(&shown)
    ));
    shown.window.connect_fullscreened_notify(glib::clone!(
        #[weak]
        shown,
        move |window| {
            let full = window.is_fullscreen();
            shown.toolbar.set_reveal_top_bars(!full);
            shown.fullscreen.set_icon_name(if full { "view-restore-symbolic" } else { "view-fullscreen-symbolic" });
            // Translators: the player's button that leaves full screen.
            shown.fullscreen.set_tooltip_text(Some(if full { tr("Leave Full Screen") } else { tr("Full Screen") }));
        }
    ));
    // Seeking as the timeline is dragged or clicked: to the nearest keyframe while it moves, which is quick.
    shown.timeline.connect_change_value(glib::clone!(
        #[weak]
        shown,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, scroll, value| {
            if let Some(player) = shown.player.borrow().as_ref() {
                let exact = !matches!(scroll, gtk::ScrollType::Jump);
                player.seek(Duration::from_secs_f64(value.max(0.0)), exact);
            }
            shown.position.set_label(&clock(Duration::from_secs_f64(value.max(0.0))));
            glib::Propagation::Proceed
        }
    ));
    let drag = gtk::GestureClick::new();
    drag.connect_pressed(glib::clone!(
        #[weak]
        shown,
        move |_, _, _, _| shown.dragging.set(true)
    ));
    drag.connect_stopped(glib::clone!(
        #[weak]
        shown,
        move |_| shown.dragging.set(false)
    ));
    drag.connect_released(glib::clone!(
        #[weak]
        shown,
        move |_, _, _, _| shown.dragging.set(false)
    ));
    drag.set_propagation_phase(gtk::PropagationPhase::Capture);
    shown.timeline.add_controller(drag);
    shown.volume.connect_value_changed(glib::clone!(
        #[weak]
        shown,
        move |scale| set_volume(&shown, scale.value(), shown.mute.is_active())
    ));
    shown.mute.connect_toggled(glib::clone!(
        #[weak]
        shown,
        move |button| set_volume(&shown, shown.volume.value(), button.is_active())
    ));
    // The controls show while the pointer moves, and hide a few seconds after it stops while it plays.
    let motion = gtk::EventControllerMotion::new();
    motion.connect_motion(glib::clone!(
        #[weak]
        shown,
        move |_, _, _| stir(&shown)
    ));
    shown.stage.add_controller(motion);
    let click = gtk::GestureClick::new();
    click.connect_released(glib::clone!(
        #[weak]
        shown,
        move |_, presses, _, _| {
            // A double click on the picture goes full screen, as in video players; one shows the controls.
            if presses == 2 && !shown.audio_only {
                toggle_fullscreen(&shown);
            }
            stir(&shown);
        }
    ));
    shown.frame.add_controller(click);
    let over = gtk::EventControllerMotion::new();
    over.connect_enter(glib::clone!(
        #[weak]
        shown,
        move |_, _, _| shown.over_controls.set(true)
    ));
    over.connect_leave(glib::clone!(
        #[weak]
        shown,
        move |_| shown.over_controls.set(false)
    ));
    shown.controls.add_controller(over);
}

fn set_volume(shown: &Shown, volume: f64, muted: bool) {
    VOLUME.with(|kept| kept.set(volume));
    MUTED.with(|kept| kept.set(muted));
    shown.volume_button.set_icon_name(volume_icon(volume, muted));
    if let Some(player) = shown.player.borrow().as_ref() {
        player.set_volume(volume);
        player.set_muted(muted);
    }
}

fn stir(shown: &Shown) {
    shown.stirred.set(std::time::Instant::now());
    shown.controls.set_reveal_child(true);
    shown.stage.set_cursor(None);
}

fn toggle(shown: &Shown) {
    let playing = shown.play.icon_name().is_some_and(|icon| icon == "media-playback-pause-symbolic");
    let Some(player) = &*shown.player.borrow() else { return };
    if playing {
        player.pause();
    } else {
        player.play();
    }
    show_playing(shown, !playing);
    stir(shown);
}

fn show_playing(shown: &Shown, playing: bool) {
    shown.play.set_icon_name(if playing { "media-playback-pause-symbolic" } else { "media-playback-start-symbolic" });
    shown.play.set_tooltip_text(Some(if playing { tr("Pause") } else { tr("Play") }));
}

fn toggle_fullscreen(shown: &Shown) {
    if shown.audio_only {
        return;
    }
    if shown.window.is_fullscreen() {
        shown.window.unfullscreen();
    } else {
        shown.window.fullscreen();
    }
}

/// Moves by `by` seconds, to the picture there.
fn step(shown: &Shown, by: f64) {
    let Some(player) = &*shown.player.borrow() else { return };
    let target = (shown.timeline.value() + by).clamp(0.0, shown.duration.get().map_or(f64::MAX, |duration| duration.as_secs_f64()));
    shown.timeline.set_value(target);
    shown.position.set_label(&clock(Duration::from_secs_f64(target)));
    player.seek(Duration::from_secs_f64(target), true);
    stir(shown);
}

/// The player's keys, as GNOME's video players have them: Space (or K) plays and pauses, the left and right arrows
/// step five seconds (J and L ten), up and down change the volume, M mutes, F (or F11) goes full screen, Escape leaves
/// full screen and else closes.
fn connect_keys(shown: &Rc<Shown>) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        shown,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, modifiers| {
            if modifiers.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK) {
                return glib::Propagation::Proceed;
            }
            match key {
                gdk::Key::space | gdk::Key::k | gdk::Key::K | gdk::Key::AudioPlay | gdk::Key::AudioPause => toggle(&shown),
                gdk::Key::Left => step(&shown, -5.0),
                gdk::Key::Right => step(&shown, 5.0),
                gdk::Key::j | gdk::Key::J => step(&shown, -10.0),
                gdk::Key::l | gdk::Key::L => step(&shown, 10.0),
                gdk::Key::Home => step(&shown, -f64::MAX / 2.0),
                gdk::Key::Up => shown.volume.set_value((shown.volume.value() + 0.1).min(1.0)),
                gdk::Key::Down => shown.volume.set_value((shown.volume.value() - 0.1).max(0.0)),
                gdk::Key::m | gdk::Key::M => shown.mute.set_active(!shown.mute.is_active()),
                gdk::Key::f | gdk::Key::F | gdk::Key::F11 => toggle_fullscreen(&shown),
                gdk::Key::Escape if shown.window.is_fullscreen() => shown.window.unfullscreen(),
                gdk::Key::Escape => shown.window.close(),
                _ => return glib::Propagation::Proceed,
            }
            stir(&shown);
            glib::Propagation::Stop
        }
    ));
    shown.window.add_controller(keys);
}

/// Asks the server for the file's start, then plays it the way its answer allows.
fn start(view: &Rc<ConversationView>, file: &FileRef, shown: &Rc<Shown>) {
    let (client, user, path) = (view.session.client.clone(), view.own_user().to_string(), file.path.clone());
    let folder = view.store.cache_folder(vox_core::playing::PLAYING_FOLDER);
    // A copy an earlier player left (a crash) goes now.
    let _ = std::fs::remove_dir_all(&folder);
    let size = file.size;
    let (fetched_client, fetched_user, fetched_file) = (client.clone(), user.clone(), file.clone());
    tasks::run(async move { client.read_file_from(&user, &path, 0).await }, glib::clone!(
        #[weak]
        shown,
        move |answer| {
            let reader = match answer {
                Ok(reader) => reader,
                Err(error) => {
                    vox_core::failure::log(vox_core::failure::Action::Play, &error);
                    return show_reason(&shown, &CannotPlay::Unreadable(Some(vox_core::failure::Kind::of(&error))));
                }
            };
            let total = reader.total.or(size);
            match way(reader.ranged, total, Container::of(&fetched_file)) {
                Way::Stream => {
                    let source = vox_linux::player::DavSource::new(fetched_client, fetched_user, fetched_file.path.clone(), tasks::runtime().handle().clone(), reader);
                    open(&shown, Source::Stream(Box::new(source), total.unwrap_or(0)));
                }
                Way::FetchFirst => {
                    drop(reader);
                    let cleaned = folder.clone();
                    shown.window.connect_destroy(move |_| {
                        let _ = std::fs::remove_dir_all(&cleaned);
                    });
                    tasks::run(crate::message::fetch_to_cache(fetched_client, fetched_user, fetched_file, folder), glib::clone!(
                        #[weak]
                        shown,
                        move |fetched| match fetched {
                            Ok(path) => open(&shown, Source::File(path)),
                            Err(error) => {
                                vox_core::failure::log(vox_core::failure::Action::Play, &error);
                                show_reason(&shown, &CannotPlay::Unreadable(Some(vox_core::failure::Kind::of(&error))))
                            }
                        }
                    ));
                }
                Way::TooLarge => show_reason(&shown, &CannotPlay::TooLargeWhole),
            }
        }
    ));
}

/// Starts the player on `source`, with the pictures sent here as they come due and its state read four times a
/// second while the window is open.
fn open(shown: &Rc<Shown>, source: Source) {
    let pictures = match (shown.audio_only, shown.yuv.is_some()) {
        (true, _) => Pictures::None,
        (false, true) => Pictures::Yuv,
        (false, false) => Pictures::Rgb,
    };
    let (ready, frames) = async_channel::bounded::<()>(1);
    let sink = std::env::var("VOX_NUBIS_SPEAKER").ok();
    let player = match Player::open(source, pictures, sink.as_deref(), move || {
        let _ = ready.try_send(());
    }) {
        Ok(player) => player,
        Err(error) => {
            eprintln!("vox-nubis: player: {}", vox_core::failure::redact(&error.to_string()));
            return show_reason(shown, &CannotPlay::Other);
        }
    };
    player.set_volume(shown.volume.value());
    player.set_muted(shown.mute.is_active());
    *shown.player.borrow_mut() = Some(player);
    let weak = Rc::downgrade(shown);
    glib::spawn_future_local(async move {
        while frames.recv().await.is_ok() {
            let Some(shown) = weak.upgrade() else { break };
            let frame = shown.player.borrow().as_ref().and_then(Player::take_frame);
            if let Some(frame) = frame {
                shown.spinner.set_visible(false);
                let (across, down) = frame.pixel_aspect;
                let texture = texture(frame, shown.yuv);
                let ratio = (texture.width() as f32 * across as f32) / (texture.height().max(1) as f32 * down as f32);
                if (shown.frame.ratio() - ratio).abs() > 0.001 {
                    shown.frame.set_ratio(ratio);
                }
                shown.picture.set_paintable(Some(&texture));
            }
        }
    });
    let weak = Rc::downgrade(shown);
    // Ends by itself once the player is gone: it failed, or the window closed.
    glib::timeout_add_local(Duration::from_millis(250), move || {
        let Some(shown) = weak.upgrade() else { return glib::ControlFlow::Break };
        let status = shown.player.borrow().as_ref().map(Player::status);
        match status {
            Some(status) => follow(&shown, status),
            None => glib::ControlFlow::Break,
        }
    });
    // Plays at once, as a click on a video means to see it.
    if let Some(player) = shown.player.borrow().as_ref() {
        player.play();
    }
    show_playing(shown, true);
}

/// Shows where the player is; stops following once it failed.
fn follow(shown: &Rc<Shown>, status: Status) -> glib::ControlFlow {
    if let Some(failure) = status.failure {
        shown.player.borrow_mut().take();
        show_reason(shown, &cannot_play(&failure));
        if let Failure::Missing(missing) = failure {
            offer_install(shown, missing);
        }
        return glib::ControlFlow::Break;
    }
    // A video whose pictures cannot be decoded is not played for its sound alone: it says what is missing.
    if !shown.audio_only && status.missing.iter().any(Missing::is_video_decoder) {
        let missing: Vec<Missing> = shown.missing.borrow().iter().cloned().chain(status.missing).collect();
        return follow(shown, Status { failure: Some(Failure::Missing(missing)), ..Status::default() });
    }
    if !status.missing.is_empty() {
        let names: Vec<String> = status.missing.iter().map(|missing| missing.description.clone()).collect();
        // Translators: a banner over a video that plays without a part (its sound, say); {codecs} names what is
        // missing, as GStreamer describes it ("AAC decoder").
        shown.banner.set_title(&fill(tr("Part of this file cannot be played here: {codecs} is not installed"), &[("codecs", &names.join(", "))]));
        shown.banner.set_revealed(true);
        shown.missing.borrow_mut().extend(status.missing);
        if vox_linux::player::can_install_codecs() {
            // Translators: the button that asks the system to install a missing codec.
            shown.banner.set_button_label(Some(tr("Install…")));
            let weak = Rc::downgrade(shown);
            shown.banner.connect_button_clicked(move |_| {
                if let Some(shown) = weak.upgrade() {
                    install(&shown, shown.missing.borrow().clone());
                }
            });
        }
    }
    if let Some(duration) = status.duration {
        if shown.duration.replace(Some(duration)) != Some(duration) {
            shown.timeline.set_range(0.0, duration.as_secs_f64().max(0.1));
            shown.length.set_label(&clock(duration));
            shown.timeline.set_sensitive(true);
            shown.play.set_sensitive(true);
        }
    }
    if !shown.dragging.get() {
        shown.timeline.set_value(status.position.as_secs_f64());
        shown.position.set_label(&clock(status.position));
    }
    if shown.audio_only && status.duration.is_some() {
        shown.spinner.set_visible(false);
    }
    let playing = status.playing && !status.ended;
    show_playing(shown, playing);
    // Hidden a few seconds after the pointer stopped, while it plays (and not over a popover or the controls).
    let idle = shown.stirred.get().elapsed() > Duration::from_secs(3);
    if playing && idle && !shown.audio_only && !shown.volume_button.is_active() && !shown.over_controls.get() {
        shown.controls.set_reveal_child(false);
        if shown.window.is_fullscreen() {
            shown.stage.set_cursor_from_name(Some("none"));
        }
    } else if !playing {
        shown.controls.set_reveal_child(true);
    }
    glib::ControlFlow::Continue
}

/// The core's words for why a file does not play, from GStreamer's, which go to the log.
fn cannot_play(failure: &Failure) -> CannotPlay {
    match failure {
        Failure::Missing(missing) => CannotPlay::MissingCodecs(missing.iter().map(|missing| missing.description.clone()).collect()),
        Failure::Read(reason) => {
            eprintln!("vox-nubis: player: reading the file: {}", vox_core::failure::redact(reason));
            CannotPlay::Unreadable(None)
        }
        Failure::Other(reason) => {
            eprintln!("vox-nubis: player: {}", vox_core::failure::redact(reason));
            CannotPlay::Other
        }
    }
}

fn show_reason(shown: &Shown, reason: &CannotPlay) {
    show_problem(shown, &reason.title(), &reason.text());
}

fn show_problem(shown: &Shown, title: &str, text: &str) {
    shown.spinner.set_visible(false);
    shown.picture.set_paintable(gdk::Paintable::NONE);
    shown.problem.set_icon_name(Some("dialog-warning-symbolic"));
    shown.problem.set_title(title);
    shown.problem.set_description(Some(&glib::markup_escape_text(text)));
    shown.problem.set_visible(true);
    shown.controls.set_visible(false);
}

/// An Install… button under the message where the system has GStreamer's codec installer (PackageKit's).
fn offer_install(shown: &Rc<Shown>, missing: Vec<Missing>) {
    if !vox_linux::player::can_install_codecs() || missing.iter().all(|part| part.installer_detail.is_none()) {
        return;
    }
    let button = gtk::Button::builder().label(tr("Install…")).halign(gtk::Align::Center).css_classes(["pill", "suggested-action"]).build();
    let weak = Rc::downgrade(shown);
    button.connect_clicked(move |_| {
        if let Some(shown) = weak.upgrade() {
            install(&shown, missing.clone());
        }
    });
    shown.problem_actions.prepend(&button);
}

/// Asks the system's codec installer for the parts missing; once it installed them, the file plays when opened
/// again.
fn install(shown: &Rc<Shown>, missing: Vec<Missing>) {
    let details: Vec<String> = missing.into_iter().filter_map(|part| part.installer_detail).collect();
    let weak = Rc::downgrade(shown);
    let (done, answer) = async_channel::bounded(1);
    vox_linux::player::install_codecs(&details, move |installed| {
        let _ = done.try_send(installed);
    });
    glib::spawn_future_local(async move {
        let Ok(installed) = answer.recv().await else { return };
        let Some(shown) = weak.upgrade() else { return };
        if installed {
            // Translators: after the system installed a missing codec.
            shown.problem.set_description(Some(tr("Installed. Close the player and open the file again to play it.")));
            shown.problem.set_child(gtk::Widget::NONE);
        }
    });
}

/// A picture as a texture GTK draws as it is: YUV with its colours where GTK takes it, else RGB.
fn texture(frame: Frame, yuv: Option<YuvUpload>) -> gdk::Texture {
    let (width, height) = (frame.width as i32, frame.height as i32);
    match (frame.format, yuv) {
        (FrameFormat::I420 | FrameFormat::Nv12, Some(yuv)) => {
            // GTK takes 4:2:0 pictures only in whole 2x2 blocks: an odd last column or row is left out.
            let (width, height) = (width & !1, height & !1);
            // GDK's GDK_MEMORY_G8_B8R8_420 (NV12) and GDK_MEMORY_G8_B8_R8_420 (I420), GTK 4.20.
            let format = if frame.format == FrameFormat::Nv12 { 33 } else { 46 };
            let mut builder = gdk::MemoryTextureBuilder::new()
                .set_bytes(Some(&frame.bytes))
                .set_width(width)
                .set_height(height)
                .set_format(gdk::MemoryFormat::__Unknown(format))
                .set_stride(frame.strides[0]);
            if let Some(state) = colour_state(frame.colour, frame.height) {
                builder = builder.set_color_state(&state);
            }
            let raw = builder.to_glib_none().0;
            // SAFETY: GTK 4.20's calls (YuvUpload::find), on a live builder, for the planes this format has.
            unsafe {
                for plane in 0..frame.strides.len() {
                    (yuv.set_stride_for_plane)(raw, plane as u32, frame.strides[plane]);
                    (yuv.set_offset)(raw, plane as u32, frame.offsets[plane]);
                }
            }
            builder.build()
        }
        (format, _) => {
            let memory = if format == FrameFormat::Bgrx { gdk::MemoryFormat::B8g8r8x8 } else { gdk::MemoryFormat::R8g8b8x8 };
            let offset = frame.offsets.first().copied().unwrap_or(0);
            let bytes = if offset == 0 { frame.bytes } else { glib::Bytes::from_bytes(&frame.bytes, offset..) };
            gdk::MemoryTexture::new(width, height, memory, &bytes, frame.strides[0]).upcast()
        }
    }
}

/// The picture's colours for GTK, from what the file says, else BT.709 (HD) or BT.601 (smaller), narrow range.
fn colour_state(colour: Option<vox_linux::player::Cicp>, height: u32) -> Option<gdk::ColorState> {
    let fallback_matrix = if height >= 720 { 1 } else { 6 };
    let colour = colour.unwrap_or(vox_linux::player::Cicp { primaries: 1, transfer: 1, matrix: fallback_matrix, full_range: false });
    // 2 is "unspecified" in each.
    let primaries = if colour.primaries == 2 { 1 } else { colour.primaries };
    let transfer = if colour.transfer == 2 { 1 } else { colour.transfer };
    let matrix = if colour.matrix == 2 { fallback_matrix } else { colour.matrix };
    let state = |primaries: u32, transfer: u32, matrix: u32| {
        let params = gdk::CicpParams::new();
        params.set_color_primaries(primaries);
        params.set_transfer_function(transfer);
        params.set_matrix_coefficients(matrix);
        params.set_range(if colour.full_range { gdk::CicpRange::Full } else { gdk::CicpRange::Narrow });
        params.build_color_state().ok()
    };
    // GTK knows fewer transfer functions than files name: BT.709's is the usual one.
    state(primaries, transfer, matrix).or_else(|| state(primaries, 1, matrix)).or_else(|| state(1, 1, 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gstreamer_s_failures_become_the_core_s_words() {
        let missing = Failure::Missing(vec![Missing { description: "H.264 (High Profile) decoder".into(), installer_detail: None }]);
        assert_eq!(cannot_play(&missing), CannotPlay::MissingCodecs(vec!["H.264 (High Profile) decoder".into()]));
        assert_eq!(cannot_play(&Failure::Read("404".into())), CannotPlay::Unreadable(None));
        assert_eq!(cannot_play(&Failure::Other("Internal data stream error.".into())), CannotPlay::Other);
    }
}
