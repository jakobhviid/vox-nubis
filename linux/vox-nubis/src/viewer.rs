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

/// The pictures of the conversation as loaded, in the timeline's order, with their message's id: one file may be
/// shared in more than one message.
fn pictures(view: &ConversationView) -> Vec<(i64, FileRef)> {
    view.items()
        .iter()
        .filter_map(|item| match item {
            Item::Message(message) if !message.is_deleted() => Some(message.files().into_iter().map(|file| (message.id, file)).collect::<Vec<_>>()),
            _ => None,
        })
        .flatten()
        .filter(|(_, file)| file.is_image() && crate::heif::shows_as_picture(file))
        .collect()
}

/// Shows a picture (of message `message_id`) large, among the conversation's others.
pub fn show(view: &Rc<ConversationView>, message_id: i64, file: &FileRef) {
    let all = pictures(view);
    let start = all.iter().position(|(message, known)| *message == message_id && known.id == file.id);
    let set: Vec<FileRef> = all.into_iter().map(|(_, file)| file).collect();
    let (set, start) = match start {
        Some(start) => (set, start),
        None => (vec![file.clone()], 0),
    };
    show_pictures(view, set, start);
}

/// Shows the pictures of `set` large, from the one at `start`: a conversation's shared pictures, say.
pub fn show_pictures(view: &Rc<ConversationView>, set: Vec<FileRef>, start: usize) {
    if start >= set.len() {
        return;
    }
    let parent = view.widget().root().and_downcast::<gtk::Window>();
    let (width, height) = parent.as_ref().map_or((900, 700), |window| (window.width(), window.height()));

    let picture = gtk::Picture::builder().content_fit(gtk::ContentFit::Contain).can_shrink(true).vexpand(true).hexpand(true).build();
    let spinner = adw::Spinner::builder().width_request(32).height_request(32).halign(gtk::Align::Center).valign(gtk::Align::Center).build();
    // Translators: buttons of the picture viewer, which shows a conversation's pictures one at a time.
    let previous = gtk::Button::builder().icon_name("go-previous-symbolic").tooltip_text(tr("Previous Picture")).css_classes(["osd", "circular"]).halign(gtk::Align::Start).valign(gtk::Align::Center).margin_start(12).build();
    let next = gtk::Button::builder().icon_name("go-next-symbolic").tooltip_text(tr("Next Picture")).css_classes(["osd", "circular"]).halign(gtk::Align::End).valign(gtk::Align::Center).margin_end(12).build();
    // Translators: the picture viewer, where a picture could not be loaded (offline, or gone from the server).
    let missing = adw::StatusPage::builder().icon_name("image-missing-symbolic").title(tr("Cannot Show the Picture")).description(tr("It could not be loaded. Try again later.")).visible(false).build();
    let overlay = gtk::Overlay::builder().child(&picture).build();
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
    let at = Rc::new(Cell::new(start));
    // A picture still loading when another is shown is dropped when it arrives.
    let showing = Rc::new(RefCell::new(String::new()));
    let load = {
        let (set, at, showing, view) = (set.clone(), at.clone(), showing.clone(), view.clone());
        let (picture, spinner, title, previous, next, missing) = (picture.clone(), spinner.clone(), title.clone(), previous.clone(), next.clone(), missing.clone());
        Rc::new(move || {
            let file = set[at.get()].clone();
            title.set_title(&file.name);
            // Translators: the picture viewer's subtitle: which picture of how many (3 of 12).
            title.set_subtitle(&if set.len() > 1 { fill(tr("{position} of {count}"), &[("position", &(at.get() + 1)), ("count", &set.len())]) } else { String::new() });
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
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed({
        let step = step.clone();
        move |_, key, _, _| match key {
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
