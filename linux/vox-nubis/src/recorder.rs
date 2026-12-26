//! Recording a voice message from the composer (DESIGN.md, "The composer"; SPEC.md, "Voice messages"): the
//! microphone button beside Send, and the recorder that takes the composer's row while it records and while the
//! recording is reviewed. Its rules are the core's (`vox_core::voice_recording`): held, the button records until it is
//! let go; clicked, it records until Stop; then the recording is played back, sent or deleted. The recording itself is
//! `vox_linux::recording` (GStreamer), played back with `vox_linux::playback`, and sent through the outbox as Talk's
//! voice message (`ConversationView::send_voice_message`).
//!
//! The button stays where it is from the press to the release (it turns into Stop, then Send), so a held press is
//! never cut short by the row changing under it. Nothing ticks while nothing records or plays.

use crate::conversation::ConversationView;
use adw::prelude::*;
use gtk::glib;
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::time::Instant;
use vox_core::voice_recording::{self, Failure, Recorder, State, Step, Words};

pub struct VoiceRecorder {
    view: Weak<ConversationView>,
    /// The button and, while busy, the recorder's bar before it.
    widget: gtk::Box,
    row: gtk::Box,
    composer: gtk::Widget,
    button: gtk::Button,
    bar: gtk::Box,
    dot: gtk::Image,
    play: gtk::Button,
    meter: gtk::LevelBar,
    progress: gtk::ProgressBar,
    time: gtk::Label,
    words: Words,
    recorder: RefCell<Recorder>,
    recording: RefCell<Option<vox_linux::recording::Recording>>,
    playback: RefCell<Option<vox_linux::playback::Playback>>,
    /// The recording's file and its name, until sent or deleted.
    file: RefCell<Option<(PathBuf, String)>>,
    ticking: RefCell<Option<glib::SourceId>>,
    playing: RefCell<Option<glib::SourceId>>,
    /// The row's other parts hidden while the recorder is busy.
    hidden: RefCell<Vec<gtk::Widget>>,
    /// The press began on Send (in review): its release sends.
    sends_on_release: Cell<bool>,
    /// When the pointer last pressed or let go of the button: the button's own click after it is the same press.
    pointer_ms: Cell<Option<u64>>,
    allowed: Cell<bool>,
    started: Instant,
}

impl VoiceRecorder {
    /// The recorder of `view`'s composer, whose row is `row` and text field `composer`. Its widget goes into the row.
    pub fn new(view: &Rc<ConversationView>, row: &gtk::Box, composer: &impl IsA<gtk::Widget>) -> Rc<Self> {
        let words = voice_recording::words();
        let button = gtk::Button::builder().css_classes(["flat", "circular"]).valign(gtk::Align::End).build();
        let delete = gtk::Button::builder().icon_name("user-trash-symbolic").tooltip_text(&words.delete).css_classes(["flat", "circular"]).valign(gtk::Align::Center).build();
        delete.update_property(&[gtk::accessible::Property::Label(&words.delete)]);
        let dot = gtk::Image::builder().icon_name("media-record-symbolic").css_classes(["error"]).valign(gtk::Align::Center).build();
        dot.set_accessible_role(gtk::AccessibleRole::Presentation);
        let play = gtk::Button::builder().css_classes(["flat", "circular"]).valign(gtk::Align::Center).visible(false).build();
        let meter = gtk::LevelBar::builder().min_value(0.0).max_value(1.0).hexpand(true).valign(gtk::Align::Center).build();
        meter.update_property(&[gtk::accessible::Property::Label(&words.level)]);
        let progress = gtk::ProgressBar::builder().hexpand(true).valign(gtk::Align::Center).visible(false).build();
        let time = gtk::Label::builder().css_classes(["numeric"]).width_chars(5).xalign(1.0).build();
        let bar = gtk::Box::builder().spacing(10).hexpand(true).visible(false).css_classes(["voice-recorder"]).build();
        bar.append(&delete);
        bar.append(&dot);
        bar.append(&play);
        bar.append(&meter);
        bar.append(&progress);
        bar.append(&time);
        let widget = gtk::Box::builder().spacing(6).build();
        widget.append(&bar);
        widget.append(&button);
        let this = Rc::new(VoiceRecorder {
            view: Rc::downgrade(view),
            widget,
            row: row.clone(),
            composer: composer.clone().upcast(),
            button,
            bar,
            dot,
            play,
            meter,
            progress,
            time,
            words,
            recorder: RefCell::new(Recorder::default()),
            recording: RefCell::new(None),
            playback: RefCell::new(None),
            file: RefCell::new(None),
            ticking: RefCell::new(None),
            playing: RefCell::new(None),
            hidden: RefCell::new(Vec::new()),
            sends_on_release: Cell::new(false),
            pointer_ms: Cell::new(None),
            allowed: Cell::new(true),
            started: Instant::now(),
        });
        // A press and its release, before the button's own click: held, it records until let go.
        let press = gtk::GestureClick::builder().button(gtk::gdk::BUTTON_PRIMARY).propagation_phase(gtk::PropagationPhase::Capture).build();
        press.connect_pressed(glib::clone!(
            #[weak]
            this,
            move |gesture, _, _, _| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                this.pointer_ms.set(Some(this.now()));
                if matches!(this.recorder.borrow().state(), State::Review { .. }) {
                    this.sends_on_release.set(true);
                    return;
                }
                let step = this.recorder.borrow_mut().press(this.now(), this.in_call());
                this.act(step);
            }
        ));
        press.connect_end(glib::clone!(
            #[weak]
            this,
            move |_, _| {
                this.pointer_ms.set(Some(this.now()));
                if this.sends_on_release.take() {
                    let step = this.recorder.borrow_mut().send();
                    this.act(step);
                    return;
                }
                let step = this.recorder.borrow_mut().release(this.now());
                this.act(step);
            }
        ));
        this.button.add_controller(press);
        // The keyboard and a screen reader activate it without a press: a click.
        this.button.connect_clicked(glib::clone!(
            #[weak]
            this,
            move |_| {
                // The pointer's press and release did it already; the button clicks after them too.
                if this.pointer_ms.get().is_some_and(|at| this.now().saturating_sub(at) < 500) {
                    return;
                }
                let step = if matches!(this.recorder.borrow().state(), State::Review { .. }) {
                    this.recorder.borrow_mut().send()
                } else {
                    let (now, in_call) = (this.now(), this.in_call());
                    this.recorder.borrow_mut().click(now, in_call)
                };
                this.act(step);
            }
        ));
        delete.connect_clicked(glib::clone!(
            #[weak]
            this,
            move |_| this.cancel()
        ));
        this.play.connect_clicked(glib::clone!(
            #[weak]
            this,
            move |_| this.toggle_playing()
        ));
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            this,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key == gtk::gdk::Key::Escape && this.recorder.borrow().busy() {
                    this.cancel();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        this.widget.add_controller(keys);
        this.show();
        this
    }

    /// The button, and the recorder beside it while it is busy: goes into the composer's row.
    pub fn widget(&self) -> &gtk::Box {
        &self.widget
    }

    /// Recording is offered where the server takes files from the person here, as File… is.
    pub fn set_allowed(&self, allowed: bool) {
        self.allowed.set(allowed);
        self.show();
    }

    fn now(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    fn in_call(&self) -> bool {
        self.view.upgrade().and_then(|view| view.window()).is_some_and(|window| window.in_any_call())
    }

    fn cancel(self: &Rc<Self>) {
        let step = self.recorder.borrow_mut().cancel();
        self.act(step);
    }

    /// Does what the core answered, then shows the state and says what it has to say.
    fn act(self: &Rc<Self>, step: Step) {
        match step {
            Step::Nothing => {}
            Step::Start => self.start(),
            Step::Stop => self.stop(),
            Step::Discard => self.discard(),
            Step::Send => self.send(),
        }
        self.show();
        let notice = self.recorder.borrow_mut().take_notice();
        if let Some(notice) = notice {
            self.say(&notice.text, notice.shown);
        }
    }

    /// Words for the person: a toast, which a screen reader hears too; not `shown`, only heard.
    fn say(&self, text: &str, shown: bool) {
        match self.view.upgrade() {
            Some(view) if shown => view.toast(text),
            _ => self.widget.announce(text, gtk::AccessibleAnnouncementPriority::Medium),
        }
    }

    fn start(self: &Rc<Self>) {
        use std::os::unix::fs::DirBuilderExt;
        let Some(view) = self.view.upgrade() else { return };
        let offset = glib::DateTime::now_local().map(|now| now.utc_offset().as_seconds()).unwrap_or(0);
        let file_type = vox_linux::recording::file_type();
        let name = voice_recording::file_name(vox_core::now_seconds(), offset, file_type);
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_nanos()).unwrap_or_default();
        let folder = view.store.outgoing_folder().join(format!("voice-{stamp:x}"));
        if let Err(error) = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder) {
            log::warn!("voice message: no folder for the recording: {error}");
            let step = self.recorder.borrow_mut().failed(Failure::NotSaved);
            return self.act(step);
        }
        let path = folder.join(&name);
        let source = std::env::var("VOX_NUBIS_MICROPHONE").ok();
        let chosen = Some(view.store.settings().microphone).filter(|name| !name.is_empty());
        *self.file.borrow_mut() = Some((path.clone(), name));
        match vox_linux::recording::Recording::start(&path, file_type, source.as_deref(), chosen.as_deref()) {
            Ok(recording) => {
                log::info!("voice message: recording");
                *self.recording.borrow_mut() = Some(recording);
                self.meter.set_value(0.0);
                self.widget.announce(&self.words.recording, gtk::AccessibleAnnouncementPriority::Medium);
                let tick = glib::timeout_add_local(voice_recording::TICK, glib::clone!(
                    #[weak(rename_to = this)]
                    self,
                    #[upgrade_or]
                    glib::ControlFlow::Break,
                    move || this.tick()
                ));
                if let Some(old) = self.ticking.borrow_mut().replace(tick) {
                    old.remove();
                }
            }
            Err(error) => {
                log::warn!("voice message: the microphone did not open: {error}");
                let failure = if source.is_none() && vox_linux::media::devices(vox_linux::media::DeviceKind::Microphone).is_empty() { Failure::NoMicrophone } else { Failure::NotOpened };
                let step = self.recorder.borrow_mut().failed(failure);
                self.act(step);
            }
        }
    }

    /// While recording: the level, the time, the longest, a call, and a microphone that stopped.
    fn tick(self: &Rc<Self>) -> glib::ControlFlow {
        let heard = match self.recording.borrow().as_ref() {
            Some(recording) => recording.heard(),
            None => {
                self.ticking.borrow_mut().take();
                return glib::ControlFlow::Break;
            }
        };
        if let Some(level) = heard.level {
            self.meter.set_value(voice_recording::meter(level));
        }
        if let Some(trouble) = heard.trouble {
            log::warn!("voice message: the microphone stopped: {trouble}");
            self.ticking.borrow_mut().take();
            let step = self.recorder.borrow_mut().failed(Failure::Stopped);
            self.act(step);
            return glib::ControlFlow::Break;
        }
        let (now, in_call) = (self.now(), self.in_call());
        let step = self.recorder.borrow_mut().tick(now, in_call);
        if step != Step::Nothing {
            self.ticking.borrow_mut().take();
            self.act(step);
            return glib::ControlFlow::Break;
        }
        self.show_time();
        glib::ControlFlow::Continue
    }

    fn stop_ticking(&self) {
        if let Some(ticking) = self.ticking.borrow_mut().take() {
            ticking.remove();
        }
    }

    fn stop(self: &Rc<Self>) {
        self.stop_ticking();
        let Some(recording) = self.recording.borrow_mut().take() else { return };
        let Some((path, _)) = self.file.borrow().clone() else { return };
        let (sender, receiver) = async_channel::bounded(1);
        recording.finish(&path, move |result| {
            let _ = sender.send_blocking(result);
        });
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = this)]
            self,
            async move {
                let Ok(result) = receiver.recv().await else { return };
                let step = match result {
                    Ok(length) => this.recorder.borrow_mut().finished(Some(length)),
                    Err(error) => {
                        log::warn!("voice message: the file did not close: {error}");
                        this.recorder.borrow_mut().failed(Failure::NotSaved)
                    }
                };
                this.act(step);
            }
        ));
    }

    /// The recording goes: stopped, unplayed, its file and folder deleted (one still closing is deleted once closed,
    /// as the core answers its end with this again).
    fn discard(&self) {
        self.stop_ticking();
        self.stop_playing();
        self.playback.borrow_mut().take();
        self.recording.borrow_mut().take();
        if let Some((path, _)) = self.file.borrow_mut().take() {
            remove_recording(&path);
        }
    }

    fn send(self: &Rc<Self>) {
        self.stop_playing();
        self.playback.borrow_mut().take();
        let file = self.file.borrow_mut().take();
        if let (Some(view), Some((path, name))) = (self.view.upgrade(), file) {
            log::info!("voice message: sent to the outbox");
            view.send_voice_message(path, name);
        }
        self.recorder.borrow_mut().sent();
        self.composer.grab_focus();
    }

    /// Play or Pause in review, from the file as it is.
    fn toggle_playing(self: &Rc<Self>) {
        if self.playing.borrow_mut().take().map(|ticking| ticking.remove()).is_some() {
            if let Some(playback) = self.playback.borrow().as_ref() {
                let _ = playback.pause();
            }
            self.show_play(false);
            return;
        }
        if self.playback.borrow().is_none() {
            let Some((path, _)) = self.file.borrow().clone() else { return };
            match vox_linux::playback::Playback::open(&path, std::env::var("VOX_NUBIS_SPEAKER").ok().as_deref()) {
                Ok(playback) => *self.playback.borrow_mut() = Some(playback),
                Err(error) => {
                    log::warn!("voice message: the recording does not play: {error}");
                    // Translators: a toast when a voice message could not be fetched or played.
                    self.say(vox_core::i18n::tr("Cannot play the voice message."), true);
                    return;
                }
            }
        }
        if let Some(playback) = self.playback.borrow().as_ref() {
            if playback.play().is_err() {
                return;
            }
        }
        self.show_play(true);
        let ticking = glib::timeout_add_local(voice_recording::TICK, glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move || {
                let Some(progress) = this.playback.borrow().as_ref().map(|playback| playback.progress()) else { return glib::ControlFlow::Break };
                let length = this.recorder.borrow().elapsed(0);
                let length = progress.duration.unwrap_or(length);
                if progress.ended || progress.error.is_some() {
                    this.playing.borrow_mut().take();
                    this.show_play(false);
                    this.progress.set_fraction(0.0);
                    this.show_time();
                    return glib::ControlFlow::Break;
                }
                if !length.is_zero() {
                    this.progress.set_fraction((progress.position.as_secs_f64() / length.as_secs_f64()).clamp(0.0, 1.0));
                }
                this.time.set_label(&format!("{} / {}", vox_core::playing::clock(progress.position), vox_core::playing::clock(length)));
                glib::ControlFlow::Continue
            }
        ));
        *self.playing.borrow_mut() = Some(ticking);
    }

    fn stop_playing(&self) {
        if let Some(ticking) = self.playing.borrow_mut().take() {
            ticking.remove();
        }
        self.show_play(false);
        self.progress.set_fraction(0.0);
    }

    fn show_play(&self, playing: bool) {
        let (icon, name) = if playing { ("media-playback-pause-symbolic", &self.words.pause) } else { ("media-playback-start-symbolic", &self.words.play) };
        self.play.set_icon_name(icon);
        self.play.set_tooltip_text(Some(name));
        self.play.update_property(&[gtk::accessible::Property::Label(name)]);
    }

    fn show_time(&self) {
        let shown = self.recorder.borrow().shown_time(self.now());
        if self.time.label() != shown {
            self.time.set_label(&shown);
        }
    }

    /// The button and the bar as the state is: idle, the microphone; recording, Stop with the meter; review, Send
    /// with Play.
    fn show(&self) {
        let state = self.recorder.borrow().state().clone();
        let busy = !matches!(state, State::Idle | State::Failed { .. });
        let (icon, name, class) = match state {
            State::Recording { .. } | State::Finishing { .. } => ("media-playback-stop-symbolic", self.words.stop.clone(), Some("destructive-action")),
            State::Review { .. } | State::Sending => ("vox-send-symbolic", self.words.send.clone(), Some("suggested-action")),
            State::Idle | State::Failed { .. } => ("audio-input-microphone-symbolic", self.words.record.clone(), None),
        };
        if self.button.icon_name().as_deref() != Some(icon) {
            self.button.set_icon_name(icon);
            self.button.update_property(&[gtk::accessible::Property::Label(&name)]);
            self.button.set_tooltip_text(Some(if busy { &name } else { &self.words.record_tooltip }));
        }
        for possible in ["destructive-action", "suggested-action"] {
            if Some(possible) == class {
                self.button.add_css_class(possible);
            } else {
                self.button.remove_css_class(possible);
            }
        }
        if class.is_some() {
            self.button.remove_css_class("flat");
        } else {
            self.button.add_css_class("flat");
        }
        self.button.set_sensitive(!matches!(state, State::Finishing { .. } | State::Sending));
        // Stop made insensitive while the file closes took the keyboard with it: it comes back to Send.
        if busy && self.button.is_sensitive() && self.widget.root().is_some_and(|root| root.focus().is_none_or(|focus| !focus.is_sensitive() || !focus.is_mapped())) {
            self.button.grab_focus();
        }
        self.widget.set_visible(self.allowed.get() || busy);
        let recording = matches!(state, State::Recording { .. } | State::Finishing { .. });
        self.dot.set_visible(recording);
        self.meter.set_visible(recording);
        self.play.set_visible(matches!(state, State::Review { .. }));
        self.progress.set_visible(matches!(state, State::Review { .. }));
        if matches!(state, State::Review { .. }) && self.playing.borrow().is_none() {
            self.show_play(false);
        }
        self.show_time();
        // The row gives way to the recorder while it is busy, its button staying where it was pressed.
        if busy != self.bar.is_visible() {
            self.bar.set_visible(busy);
            self.widget.set_hexpand(busy);
            if busy {
                let mut hidden = self.hidden.borrow_mut();
                let mut child = self.row.first_child();
                while let Some(widget) = child {
                    child = widget.next_sibling();
                    if widget != *self.widget.upcast_ref::<gtk::Widget>() && widget.is_visible() && !widget.is::<gtk::Popover>() {
                        widget.set_visible(false);
                        hidden.push(widget);
                    }
                }
                // The text field went with the row: the keyboard is on Stop, where Escape deletes and Space stops.
                self.button.grab_focus();
            } else {
                let had_focus = self.widget.has_focus() || self.widget.focus_child().is_some();
                for widget in self.hidden.borrow_mut().drain(..) {
                    widget.set_visible(true);
                }
                if had_focus {
                    self.composer.grab_focus();
                }
            }
        }
    }
}

impl Drop for VoiceRecorder {
    fn drop(&mut self) {
        if let Some(ticking) = self.ticking.get_mut().take() {
            ticking.remove();
        }
        if let Some(playing) = self.playing.get_mut().take() {
            playing.remove();
        }
        self.recording.get_mut().take();
        self.playback.get_mut().take();
        // Never sent: nothing of it stays behind.
        if let Some((path, _)) = self.file.get_mut().take() {
            remove_recording(&path);
        }
    }
}

/// A recording's file and the folder of its own it was made in.
fn remove_recording(path: &std::path::Path) {
    let _ = std::fs::remove_file(path);
    if let Some(folder) = path.parent() {
        let _ = std::fs::remove_dir(folder);
    }
}
