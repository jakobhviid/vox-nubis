//! Pictures large, and files saved (DESIGN.md, "The picture viewer"): a picture opens in a dialog, large, with the
//! conversation's other pictures (those loaded, in the timeline's order, or the shared pictures from the details
//! panel) a click or an arrow key away; Save As downloads a file (over WebDAV, from the account's own files) to
//! where the person picks.

use crate::conversation::ConversationView;
use crate::message::Item;
use crate::tasks;
use crate::util;
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use vox_core::talk_api::rich::FileRef;
use vox_core::i18n::{fill, tr};

/// Who sent a picture, and when: the viewer's subtitle.
#[derive(Clone, Debug)]
pub struct Caption {
    pub author: String,
    /// Seconds since the epoch.
    pub timestamp: i64,
}

/// The pictures of the conversation as loaded, in the timeline's order, with their message's id and who sent each
/// when: one file may be shared in more than one message.
fn pictures(view: &ConversationView) -> Vec<(i64, FileRef, Caption)> {
    view.items()
        .iter()
        .filter_map(|item| match item {
            Item::Message(message) if !message.is_deleted() => {
                let caption = Caption { author: message.actor_display_name.clone(), timestamp: message.timestamp };
                Some(message.files().into_iter().map(|file| (message.id, file, caption.clone())).collect::<Vec<_>>())
            }
            _ => None,
        })
        .flatten()
        .filter(|(_, file, _)| file.is_image() && crate::heif::shows_as_picture(file))
        .collect()
}

/// Shows a picture (of message `message_id`) large, among the conversation's others.
pub fn show(view: &Rc<ConversationView>, message_id: i64, file: &FileRef) {
    let all = pictures(view);
    let start = all.iter().position(|(message, known, _)| *message == message_id && known.id == file.id);
    match start {
        Some(start) => {
            let (set, captions): (Vec<FileRef>, Vec<Option<Caption>>) = all.into_iter().map(|(_, file, caption)| (file, Some(caption))).unzip();
            show_pictures(view, set, captions, start);
        }
        None => show_pictures(view, vec![file.clone()], vec![None], 0),
    }
}

/// How far the viewer zooms in, from the picture fitted to the window (1).
const MOST_ZOOM: f64 = 8.0;
/// One step of zoom, by a key or a wheel's click.
const ZOOM_STEP: f64 = 1.25;

/// Shows the pictures of `set` large, from the one at `start`: a conversation's shared pictures, say. `captions`
/// holds who sent each when, where known.
pub fn show_pictures(view: &Rc<ConversationView>, set: Vec<FileRef>, captions: Vec<Option<Caption>>, start: usize) {
    if start >= set.len() {
        return;
    }
    let parent = view.widget().root().and_downcast::<gtk::Window>();
    let (width, height) = parent.as_ref().map_or((900, 700), |window| (window.width(), window.height()));

    let picture = gtk::Picture::builder().content_fit(gtk::ContentFit::Contain).can_shrink(true).vexpand(true).hexpand(true).build();
    // Fitted to the window at first; zoomed in, larger than the window and scrolled (`zoom_to`).
    let scroller = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vscrollbar_policy(gtk::PolicyType::Never).child(&picture).build();
    let spinner = adw::Spinner::builder().width_request(32).height_request(32).halign(gtk::Align::Center).valign(gtk::Align::Center).build();
    // Translators: buttons of the picture viewer, which shows a conversation's pictures one at a time.
    let previous = gtk::Button::builder().icon_name("go-previous-symbolic").tooltip_text(tr("Previous Picture")).css_classes(["osd", "circular"]).halign(gtk::Align::Start).valign(gtk::Align::Center).margin_start(12).build();
    let next = gtk::Button::builder().icon_name("go-next-symbolic").tooltip_text(tr("Next Picture")).css_classes(["osd", "circular"]).halign(gtk::Align::End).valign(gtk::Align::Center).margin_end(12).build();
    // Translators: the picture viewer, where a picture could not be loaded (offline, or gone from the server).
    let missing = adw::StatusPage::builder().icon_name("image-missing-symbolic").title(tr("Cannot Show the Picture")).description(tr("It could not be loaded. Try again later.")).visible(false).build();
    let overlay = gtk::Overlay::builder().child(&scroller).build();
    overlay.add_overlay(&missing);
    overlay.add_overlay(&spinner);
    overlay.add_overlay(&previous);
    overlay.add_overlay(&next);

    let title = adw::WindowTitle::new("", "");
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&title));
    let save = gtk::Button::builder().icon_name("document-save-symbolic").tooltip_text(tr("Save As…")).build();
    let browser = gtk::Button::builder().icon_name("web-browser-symbolic").tooltip_text(tr("Open in Browser")).build();
    header.pack_start(&save);
    header.pack_start(&browser);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&overlay));
    // Its own toasts: the window's would show under the dialog.
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&toolbar));
    let dialog = adw::Dialog::builder().child(&toasts).content_width((width - 80).max(360)).content_height((height - 80).max(300)).build();

    let set = Rc::new(set);
    let captions = Rc::new(captions);
    let at = Rc::new(Cell::new(start));
    let zoom = Rc::new(Cell::new(1.0f64));
    let zoom_to = {
        let (picture, scroller, zoom) = (picture.clone(), scroller.clone(), zoom.clone());
        Rc::new(move |level: f64| zoom_to(&picture, &scroller, &zoom, level))
    };
    // A picture still loading when another is shown is dropped when it arrives.
    let showing = Rc::new(RefCell::new(String::new()));
    let load = {
        let (set, captions, at, showing, view, zoom_to) = (set.clone(), captions.clone(), at.clone(), showing.clone(), view.clone(), zoom_to.clone());
        let (picture, spinner, title, previous, next, missing) = (picture.clone(), spinner.clone(), title.clone(), previous.clone(), next.clone(), missing.clone());
        Rc::new(move || {
            let file = set[at.get()].clone();
            title.set_title(&file.name);
            title.set_subtitle(&subtitle(captions.get(at.get()).cloned().flatten().as_ref(), at.get() + 1, set.len()));
            zoom_to(1.0);
            previous.set_visible(at.get() > 0);
            next.set_visible(at.get() + 1 < set.len());
            picture.set_paintable(gdk::Paintable::NONE);
            spinner.set_visible(true);
            missing.set_visible(false);
            *showing.borrow_mut() = file.id.clone();
            let (picture, spinner, showing, missing) = (picture.clone(), spinner.clone(), showing.clone(), missing.clone());
            // The server's preview at a screen's size: the picture as it is, for all but the largest. A HEIF picture
            // the server has no preview of is decoded here.
            let id = file.id.clone();
            crate::heif::load(&view, &file, 2048, 2048, move |texture: Option<gdk::Texture>| {
                if *showing.borrow() != id {
                    return;
                }
                spinner.set_visible(false);
                match texture {
                    Some(texture) => picture.set_paintable(Some(&texture)),
                    None => missing.set_visible(true),
                }
            });
        })
    };
    let step = {
        let (set, at, load) = (set.clone(), at.clone(), load.clone());
        Rc::new(move |by: isize| {
            let target = at.get() as isize + by;
            if target >= 0 && (target as usize) < set.len() {
                at.set(target as usize);
                load();
            }
        })
    };
    previous.connect_clicked({
        let step = step.clone();
        move |_| step(-1)
    });
    next.connect_clicked({
        let step = step.clone();
        move |_| step(1)
    });
    // Zoom: Ctrl and the wheel, a pinch, a double click (in, and back to fitted), Ctrl+plus, minus and 0, as GNOME's
    // image viewer zooms.
    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
    wheel.connect_scroll({
        let (zoom, zoom_to) = (zoom.clone(), zoom_to.clone());
        move |controller, _, dy| {
            if !controller.current_event_state().contains(gdk::ModifierType::CONTROL_MASK) || dy == 0.0 {
                return glib::Propagation::Proceed;
            }
            zoom_to(if dy < 0.0 { zoom.get() * ZOOM_STEP } else { zoom.get() / ZOOM_STEP });
            glib::Propagation::Stop
        }
    });
    scroller.add_controller(wheel);
    let pinch = gtk::GestureZoom::new();
    let pinch_start = Rc::new(Cell::new(1.0f64));
    pinch.connect_begin({
        let (zoom, pinch_start) = (zoom.clone(), pinch_start.clone());
        move |_, _| pinch_start.set(zoom.get())
    });
    pinch.connect_scale_changed({
        let zoom_to = zoom_to.clone();
        move |_, scale| zoom_to(pinch_start.get() * scale)
    });
    scroller.add_controller(pinch);
    let double = gtk::GestureClick::new();
    double.connect_pressed({
        let (zoom, zoom_to) = (zoom.clone(), zoom_to.clone());
        move |_, presses, _, _| {
            if presses == 2 {
                zoom_to(if zoom.get() > 1.0 { 1.0 } else { 2.0 });
            }
        }
    });
    picture.add_controller(double);
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed({
        let step = step.clone();
        let (zoom, zoom_to) = (zoom.clone(), zoom_to.clone());
        move |_, key, _, modifiers| match key {
            gdk::Key::plus | gdk::Key::equal | gdk::Key::KP_Add if modifiers.contains(gdk::ModifierType::CONTROL_MASK) => {
                zoom_to(zoom.get() * ZOOM_STEP);
                glib::Propagation::Stop
            }
            gdk::Key::minus | gdk::Key::KP_Subtract if modifiers.contains(gdk::ModifierType::CONTROL_MASK) => {
                zoom_to(zoom.get() / ZOOM_STEP);
                glib::Propagation::Stop
            }
            gdk::Key::_0 | gdk::Key::KP_0 if modifiers.contains(gdk::ModifierType::CONTROL_MASK) => {
                zoom_to(1.0);
                glib::Propagation::Stop
            }
            gdk::Key::Left | gdk::Key::Page_Up => {
                step(-1);
                glib::Propagation::Stop
            }
            gdk::Key::Right | gdk::Key::Page_Down | gdk::Key::space => {
                step(1);
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    });
    dialog.add_controller(keys);
    save.connect_clicked({
        let (set, at, view, toasts) = (set.clone(), at.clone(), view.clone(), toasts.downgrade());
        move |_| save_as_in(&view, &set[at.get()], toasts.upgrade())
    });
    browser.connect_clicked({
        let (set, at) = (set.clone(), at.clone());
        move |_| {
            if let Some(link) = &set[at.get()].link {
                util::open_uri(link);
            }
        }
    });
    load();
    dialog.present(parent.as_ref());
}

/// The viewer's subtitle: who sent the picture and when, and which of how many it is.
fn subtitle(caption: Option<&Caption>, position: usize, count: usize) -> String {
    match (caption, count > 1) {
        // Translators: the picture viewer's subtitle: who sent it, when, and which picture of how many
        // ("Bob, 08:56 · 3 of 12").
        (Some(caption), true) => fill(tr("{author}, {time} · {position} of {count}"), &[("author", &caption.author), ("time", &util::short_time(caption.timestamp)), ("position", &position), ("count", &count)]),
        // Translators: the picture viewer's subtitle: who sent it, and when ("Bob, 08:56").
        (Some(caption), false) => fill(tr("{author}, {time}"), &[("author", &caption.author), ("time", &util::short_time(caption.timestamp))]),
        // Translators: the picture viewer's subtitle: which picture of how many (3 of 12).
        (None, true) => fill(tr("{position} of {count}"), &[("position", &position), ("count", &count)]),
        (None, false) => String::new(),
    }
}

/// Zooms the picture to `level` times its fitted size (1 to [`MOST_ZOOM`]): fitted, it shrinks with the window;
/// zoomed in, it is that large and scrolls, the point at the middle of the view staying there.
fn zoom_to(picture: &gtk::Picture, scroller: &gtk::ScrolledWindow, zoom: &Cell<f64>, level: f64) {
    let level = level.clamp(1.0, MOST_ZOOM);
    let (Some(paintable), true) = (picture.paintable(), level > 1.0) else {
        zoom.set(1.0);
        picture.set_size_request(-1, -1);
        scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Never);
        return;
    };
    let (width, height) = (paintable.intrinsic_width().max(1) as f64, paintable.intrinsic_height().max(1) as f64);
    let (view_width, view_height) = (scroller.width().max(1) as f64, scroller.height().max(1) as f64);
    let fitted = (view_width / width).min(view_height / height);
    // Where the middle of the view is, as a share of the picture, kept there once the size changes.
    let middle = |adjustment: &gtk::Adjustment| if adjustment.upper() > 0.0 { (adjustment.value() + adjustment.page_size() / 2.0) / adjustment.upper() } else { 0.5 };
    let (across, down) = (middle(&scroller.hadjustment()), middle(&scroller.vadjustment()));
    zoom.set(level);
    picture.set_size_request((width * fitted * level) as i32, (height * fitted * level) as i32);
    scroller.set_policy(gtk::PolicyType::Automatic, gtk::PolicyType::Automatic);
    let scroller = scroller.downgrade();
    glib::idle_add_local_once(move || {
        let Some(scroller) = scroller.upgrade() else { return };
        for (adjustment, share) in [(scroller.hadjustment(), across), (scroller.vadjustment(), down)] {
            adjustment.set_value(share * adjustment.upper() - adjustment.page_size() / 2.0);
        }
    });
}

/// Downloads a file to where the person picks, saying when it is saved or why not.
pub fn save_as(view: &Rc<ConversationView>, file: &FileRef) {
    save_as_in(view, file, None);
}

/// [`save_as`], saying it in `toasts` where given (a dialog's own), else in the window.
fn save_as_in(view: &Rc<ConversationView>, file: &FileRef, toasts: Option<adw::ToastOverlay>) {
    // Translators: the title of the file chooser that saves a picture or a file.
    let chooser = gtk::FileDialog::builder().title(tr("Save As")).initial_name(&file.name).modal(true).build();
    let parent = view.widget().root().and_downcast::<gtk::Window>();
    let (view, file) = (view.clone(), file.clone());
    chooser.save(parent.as_ref(), gio::Cancellable::NONE, move |chosen| {
        let Ok(target) = chosen else { return };
        let Some(path) = target.path() else { return };
        let client = view.session.client.clone();
        // The toast names the file as it was saved, which the person may have renamed in the chooser.
        let (user, source, name) = (view.own_user().to_string(), file.path.clone(), util::saved_name(&path, &file.name));
        tasks::run(
            async move {
                let local = |source: std::io::Error| vox_core::talk_api::Error::Local { what: "writing the file", source };
                let mut writer = tokio::fs::File::create(&path).await.map_err(local)?;
                let saved = match client.download_to(&user, &source, &mut writer, |_| {}).await {
                    Ok(_) => tokio::io::AsyncWriteExt::flush(&mut writer).await.map_err(local),
                    Err(error) => Err(error),
                };
                drop(writer);
                if saved.is_err() {
                    // No empty or half file where the person chose to save it.
                    let _ = tokio::fs::remove_file(&path).await;
                }
                saved
            },
            move |result: Result<(), vox_core::talk_api::Error>| {
                let said = match result {
                    // Translators: a toast after a file was saved. {name} is the file's name.
                    Ok(()) => fill(tr("Saved {name}"), &[("name", &name)]),
                    Err(error) => vox_core::failure::say_on(vox_core::failure::Action::SaveFile, &name, &error),
                };
                match toasts.as_ref().filter(|toasts| toasts.root().is_some()) {
                    Some(toasts) => toasts.add_toast(adw::Toast::new(&said)),
                    None => view.toast(&said),
                }
            },
        );
    });
}
