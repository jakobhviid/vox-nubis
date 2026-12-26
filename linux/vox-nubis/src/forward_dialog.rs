//! Forward… from a message's menu (DESIGN.md, "Message actions"): a dialog choosing the conversations to forward it
//! to, one or several, with an optional note. It is a token field (docs/palette.md, rule 6), as the people picker is:
//! the conversations are searched by name as one types and ranked as Go To ranks them (`vox_core::forward::targets`),
//! the first match highlighted; Enter adds the highlighted one as a chip and empties the search, and a chip's button,
//! or Backspace in the empty search, takes it back. Up and Down move the highlight, the focus staying in the search.
//! With nothing typed no row is highlighted (until Down), and Enter is Forward, in the header bar: dim until one is
//! chosen, it says how many, forwards to each in turn, the note first, and closes the dialog; one toast says where it
//! went and what failed (`Window::forward_to`). A file its owner did not let be shared on is said under the preview as
//! the dialog opens (the core's withheld words); when nothing else would go, Forward stays dim.

use crate::conversation::ConversationView;
use crate::util;
use crate::window::Window;
use adw::prelude::*;
use gtk::{gdk, glib};
use std::cell::RefCell;
use std::rc::Rc;
use vox_core::driver::AccountDriver;
use vox_core::forward::Forwarded;
use vox_core::i18n::{fill, tr, tr_n};

struct Forward {
    dialog: adw::Dialog,
    search: gtk::SearchEntry,
    chips: adw::WrapBox,
    list: gtk::ListBox,
    empty: adw::StatusPage,
    send: gtk::Button,
    note: adw::EntryRow,
    window: Rc<Window>,
    account: AccountDriver,
    /// The conversation the message is in, never offered.
    from: String,
    author: String,
    forwarded: Forwarded,
    /// The conversations chosen, by token and name, in the order chosen.
    chosen: RefCell<Vec<(String, String)>>,
    /// The rows shown, by token and name, in their order.
    shown: RefCell<Vec<(String, String)>>,
}

pub fn show(view: &Rc<ConversationView>, author: &str, forwarded: Forwarded) {
    let Some(window) = view.window() else { return };
    let account = view.account().clone();
    let dialog = adw::Dialog::builder().title(tr("Forward Message")).content_width(420).content_height(600).build();
    let cancel = gtk::Button::with_label(tr("Cancel"));
    // Translators: the button that forwards a message to the conversations chosen.
    let send = gtk::Button::builder().label(tr("Forward")).css_classes(["suggested-action"]).sensitive(false).build();
    let header = adw::HeaderBar::builder().show_start_title_buttons(false).show_end_title_buttons(false).build();
    header.pack_start(&cancel);
    header.pack_end(&send);
    // What goes: its text, else its files' names.
    let preview_text = forwarded.text.clone().unwrap_or_else(|| forwarded.files.iter().map(|file| file.name.as_str()).collect::<Vec<_>>().join(", "));
    let preview = gtk::Label::builder().label(&preview_text).wrap(true).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).justify(gtk::Justification::Center).css_classes(["dim-label"]).visible(!preview_text.is_empty()).build();
    // The files that will not go, said now rather than after Forward; with nothing else to send, Forward stays dim.
    let withheld = forwarded.withheld_words();
    let withheld_label = gtk::Label::builder().label(withheld.as_deref().unwrap_or_default()).wrap(true).justify(gtk::Justification::Center).css_classes(["warning"]).visible(withheld.is_some()).build();
    if let Some(words) = &withheld {
        dialog.upcast_ref::<gtk::Widget>().update_property(&[gtk::accessible::Property::Description(words)]);
    }
    let search = gtk::SearchEntry::builder().placeholder_text(tr("Search conversations")).hexpand(true).build();
    // Translators: what a screen reader says of Forward's search, where the conversations to forward to are chosen.
    search.update_property(&[gtk::accessible::Property::Label(tr("Forward to"))]);
    let chips = adw::WrapBox::builder().child_spacing(6).line_spacing(6).visible(false).build();
    let list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::Single).valign(gtk::Align::Start).build();
    list.update_property(&[gtk::accessible::Property::Label(tr("Conversations"))]);
    let empty = adw::StatusPage::builder().icon_name("system-search-symbolic").title(tr("No Conversations Found")).css_classes(["compact"]).vexpand(true).visible(false).build();
    let scrolled_column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).margin_start(12).margin_end(12).margin_top(2).margin_bottom(6).build();
    scrolled_column.append(&list);
    scrolled_column.append(&empty);
    let scrolled = gtk::ScrolledWindow::builder().child(&scrolled_column).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build();
    // Translators: the field for a note sent with a forwarded message, before it; it may stay empty.
    let note = adw::EntryRow::builder().title(tr("Note (Optional)")).build();
    let note_list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).margin_start(12).margin_end(12).margin_bottom(12).build();
    note_list.append(&note);
    let top = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).margin_start(12).margin_end(12).margin_top(6).margin_bottom(6).build();
    top.append(&preview);
    top.append(&withheld_label);
    top.append(&search);
    top.append(&chips);
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    column.append(&top);
    column.append(&scrolled);
    column.append(&note_list);
    let content = adw::ToolbarView::new();
    content.add_top_bar(&header);
    content.set_content(Some(&column));
    dialog.set_child(Some(&content));

    let this = Rc::new(Forward {
        dialog: dialog.clone(),
        search: search.clone(),
        chips,
        list: list.clone(),
        empty,
        send: send.clone(),
        note: note.clone(),
        window,
        account,
        from: view.token.clone(),
        author: author.to_string(),
        forwarded,
        chosen: RefCell::default(),
        shown: RefCell::default(),
    });
    this.fill_list();
    search.connect_search_changed(glib::clone!(
        #[weak]
        this,
        move |_| this.fill_list()
    ));
    // Escape in the search closes the dialog, as it would anywhere else in it.
    search.connect_stop_search(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    // Enter adds the highlighted conversation; with none highlighted and nothing typed, it forwards.
    search.connect_activate(glib::clone!(
        #[weak]
        this,
        move |entry| {
            if let Some(row) = this.list.selected_row().filter(|_| this.list.is_visible()) {
                this.add(row.index().max(0) as usize);
            } else if entry.text().trim().is_empty() {
                this.forward();
            }
        }
    ));
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        this,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| this.on_search_key(key)
    ));
    search.add_controller(keys);
    list.connect_row_activated(glib::clone!(
        #[weak]
        this,
        move |_, row| this.add(row.index().max(0) as usize)
    ));
    cancel.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    send.connect_clicked(glib::clone!(
        #[weak]
        this,
        move |_| this.forward()
    ));
    // Enter in the note forwards, once a conversation is chosen.
    note.connect_entry_activated(glib::clone!(
        #[weak]
        this,
        move |_| this.forward()
    ));
    // The dialog's handlers hold it weakly; it is kept until it closes.
    let kept = RefCell::new(Some(this));
    dialog.connect_closed(move |_| {
        kept.borrow_mut().take();
    });
    dialog.present(view.widget().root().as_ref());
    search.grab_focus();
}

impl Forward {
    fn on_search_key(self: &Rc<Self>, key: gdk::Key) -> glib::Propagation {
        match key {
            // Up and Down move the highlight, the focus staying in the search.
            gdk::Key::Down | gdk::Key::KP_Down | gdk::Key::Up | gdk::Key::KP_Up => {
                let by = if matches!(key, gdk::Key::Down | gdk::Key::KP_Down) { 1 } else { -1 };
                if util::move_highlight(&self.list, by, self.search.text().trim().is_empty(), &self.search) {
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
            // Backspace in the empty search takes the last one chosen back, as in a mail's address field.
            gdk::Key::BackSpace if self.search.text().is_empty() => {
                let last = self.chosen.borrow().last().map(|(token, _)| token.clone());
                match last {
                    Some(token) => {
                        self.remove(&token);
                        glib::Propagation::Stop
                    }
                    None => glib::Propagation::Proceed,
                }
            }
            _ => glib::Propagation::Proceed,
        }
    }

    /// The conversations that match what is typed, those chosen left out, the first highlighted once something is
    /// typed.
    fn fill_list(self: &Rc<Self>) {
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        let filter = self.search.text().to_string();
        // The message's account's conversations: Talk forwards within one server.
        let conversations: Vec<_> = self.account.list().all().cloned().collect();
        let key = self.account.session().map(|session| session.account.key()).unwrap_or_default();
        let chosen = self.chosen.borrow().clone();
        let learned = self.window.palette.learned();
        let targets: Vec<_> = vox_core::forward::targets(&conversations, &self.from, &filter, &learned, &key)
            .into_iter()
            .filter(|conversation| !chosen.iter().any(|(token, _)| *token == conversation.token))
            .collect();
        self.list.set_visible(!targets.is_empty());
        self.empty.set_visible(targets.is_empty());
        let mut shown = Vec::with_capacity(targets.len());
        for conversation in targets {
            let row = adw::ActionRow::builder().title(glib::markup_escape_text(&conversation.display_name)).activatable(true).build();
            let avatar = adw::Avatar::new(32, Some(&conversation.display_name), true);
            self.window.load_conversation_avatar(conversation, &avatar);
            row.add_prefix(&avatar);
            self.list.append(&row);
            shown.push((conversation.token.clone(), conversation.display_name.clone()));
        }
        drop(learned);
        *self.shown.borrow_mut() = shown;
        let first = self.list.row_at_index(0).filter(|_| !filter.trim().is_empty());
        util::highlight(&self.list, first.as_ref(), &self.search);
    }

    /// Adds the row at `index` as a chip, and empties the search.
    fn add(self: &Rc<Self>, index: usize) {
        let Some(picked) = self.shown.borrow().get(index).cloned() else { return };
        self.chosen.borrow_mut().push(picked);
        self.chosen_changed();
        if self.search.text().is_empty() {
            self.fill_list();
        } else {
            self.search.set_text("");
        }
        self.search.grab_focus();
    }

    fn remove(self: &Rc<Self>, token: &str) {
        self.chosen.borrow_mut().retain(|(known, _)| known != token);
        self.chosen_changed();
        self.fill_list();
        self.search.grab_focus();
    }

    /// The chips, and Forward's state and words.
    fn chosen_changed(self: &Rc<Self>) {
        self.chips.remove_all();
        let chosen = self.chosen.borrow().clone();
        for (token, name) in &chosen {
            self.chips.append(&self.chip(token, name));
        }
        self.chips.set_visible(!chosen.is_empty());
        let count = chosen.len();
        self.send.set_sensitive(!self.forwarded.is_empty() && count > 0);
        let label = if count > 1 {
            // Translators: the Forward button once several conversations are chosen: {count} of them.
            fill(tr_n("Forward to {count}", "Forward to {count}", count as u64), &[("count", &count)])
        } else {
            tr("Forward").to_string()
        };
        self.send.set_label(&label);
    }

    /// A conversation chosen, as a chip: its picture, its name, and a button that takes it back.
    fn chip(self: &Rc<Self>, token: &str, name: &str) -> gtk::Box {
        let content = gtk::Box::builder().spacing(6).css_classes(["card"]).build();
        let avatar = adw::Avatar::new(24, Some(name), true);
        if let Some(conversation) = self.account.list().all().find(|conversation| conversation.token == token) {
            self.window.load_conversation_avatar(conversation, &avatar);
        }
        avatar.set_margin_start(4);
        avatar.set_margin_top(4);
        avatar.set_margin_bottom(4);
        content.append(&avatar);
        content.append(&gtk::Label::builder().label(name).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(24).build());
        let remove = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            // Translators: the tooltip of the button that takes back a conversation chosen to forward to; {name} is
            // its name.
            .tooltip_text(fill(tr("Remove {name}"), &[("name", &name)]))
            .valign(gtk::Align::Center)
            .css_classes(["flat", "circular"])
            .margin_end(2)
            .build();
        let token = token.to_string();
        remove.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.remove(&token)
        ));
        content.append(&remove);
        content
    }

    fn forward(self: &Rc<Self>) {
        let targets = self.chosen.borrow().clone();
        if targets.is_empty() || self.forwarded.is_empty() {
            return;
        }
        self.window.forward_to(&self.account, &targets, &self.author, self.forwarded.clone(), &self.note.text());
        self.dialog.close();
    }
}
