//! New Conversation (Ctrl+N; DESIGN.md, "New Conversation"): the people picker, then a one-to-one or a named group
//! with everyone chosen; or a group without people, or an open conversation to join. What a choice makes is
//! `vox_core::people`.

use crate::people_picker::{Mode, Options, PeoplePicker};
use crate::tasks;
use crate::window::Window;
use adw::prelude::*;
use gtk::glib;
use std::cell::Cell;
use std::rc::Rc;
use vox_core::people::{self, Person, Plan};
use vox_core::talk_api::conversations::{Conversation, ConversationType};
use vox_core::talk_api::Client;
use vox_core::i18n::{fill, tr, tr_in};

/// What the pages share. The dialog's widgets are held weakly: the pages' handlers hold this.
struct Context {
    window: Rc<Window>,
    client: Client,
    dialog: glib::WeakRef<adw::Dialog>,
    navigation: glib::WeakRef<adw::NavigationView>,
    toasts: glib::WeakRef<adw::ToastOverlay>,
}

impl Context {
    fn toast(&self, text: &str) {
        if let Some(toasts) = self.toasts.upgrade() {
            toasts.add_toast(adw::Toast::new(text));
        }
    }

    fn push(&self, page: &adw::NavigationPage) {
        if let Some(navigation) = self.navigation.upgrade() {
            navigation.push(page);
        }
    }

    /// Done: the dialog closes and the conversation opens in the window, put in its list first.
    fn open(&self, conversation: Conversation) {
        if let Some(dialog) = self.dialog.upgrade() {
            dialog.close();
        }
        self.window.show_conversation(conversation);
    }
}

pub fn show(window: &Rc<Window>) {
    present(window, false);
}

/// New Conversation at its page of open conversations to join (Go To's Join Open Conversation…).
pub fn show_open(window: &Rc<Window>) {
    present(window, true);
}

fn present(window: &Rc<Window>, join_open: bool) {
    let Some(session) = window.session() else { return };
    let talk = session.talk();
    let dialog = adw::Dialog::builder().title(tr("New Conversation")).content_width(480).content_height(640).build();
    let navigation = adw::NavigationView::new();
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&navigation));
    dialog.set_child(Some(&toasts));
    let context = Rc::new(Context {
        window: window.clone(),
        client: session.client.clone(),
        dialog: dialog.downgrade(),
        navigation: navigation.downgrade(),
        toasts: toasts.downgrade(),
    });

    let picker = PeoplePicker::new(session.client.clone(), &talk, Options { item: "new".into(), mode: Mode::Collect, suggest_when_empty: true, fill: true });
    // Translators: the button that opens a one-to-one conversation with the person chosen in New Conversation: to
    // talk, the verb.
    let next = gtk::Button::builder().label(tr_in("verb", "Talk")).css_classes(["suggested-action"]).visible(false).build();
    let header = adw::HeaderBar::new();
    header.pack_end(&next);

    // The other ways to start, while nothing is typed or chosen.
    let others = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).build();
    if talk.has("listable-rooms") {
        // Translators: in New Conversation: open conversations are those any user of the server may join.
        others.append(&next_row("open", tr("Join an Open Conversation"), tr("Conversations anyone here may join"), "network-workgroup-symbolic"));
    }
    others.append(&next_row("group", tr("New Group Without People"), tr("Name it now, add people later"), "vox-chat-new-symbolic"));
    let weak_picker = Rc::downgrade(&picker);
    others.connect_row_activated(glib::clone!(
        #[strong]
        context,
        #[strong]
        weak_picker,
        move |_, row| {
            let Some(picker) = weak_picker.upgrade() else { return };
            match row.widget_name().as_str() {
                "open" => context.push(&open_page(&context)),
                _ => context.push(&group_page(&context, &picker, Vec::new())),
            }
        }
    ));
    picker.set_extra(&others);

    picker.connect_changed(glib::clone!(
        #[weak]
        next,
        move |selected| match Plan::for_people(&selected) {
            None => next.set_visible(false),
            Some(Plan::OneToOne { .. }) => {
                next.set_label(tr_in("verb", "Talk"));
                next.set_tooltip_text(Some(tr("Open the one-to-one conversation")));
                next.set_visible(true);
            }
            Some(Plan::Group { .. }) => {
                // Translators: the button that goes on to name a new group conversation.
                next.set_label(tr("Next"));
                next.set_tooltip_text(Some(tr("Name the group conversation")));
                next.set_visible(true);
            }
        }
    ));
    let act = Rc::new(glib::clone!(
        #[strong]
        context,
        #[strong]
        weak_picker,
        #[weak]
        next,
        move || {
            let Some(picker) = weak_picker.upgrade() else { return };
            match picker.plan() {
                None => {}
                Some(Plan::OneToOne { user_id }) => start(&context, Plan::OneToOne { user_id }, String::new(), &next),
                Some(Plan::Group { members }) => context.push(&group_page(&context, &picker, members)),
            }
        }
    ));
    next.connect_clicked(glib::clone!(
        #[strong]
        act,
        move |_| act()
    ));
    picker.connect_activate(move || act());

    let content = picker.widget();
    content.set_margin_top(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&content));
    navigation.add(&adw::NavigationPage::builder().title(tr("New Conversation")).tag("people").child(&view).build());
    dialog.present(Some(&window.window));
    if join_open {
        navigation.push(&open_page(&context));
    }
    picker.start();
    // The picker's handlers hold it weakly: the dialog keeps it while it shows.
    let keep = std::cell::RefCell::new(Some(picker));
    dialog.connect_closed(move |_| {
        keep.take();
    });
}

/// A row that leads to a page of its own.
fn next_row(name: &str, title: &str, subtitle: &str, icon: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder().title(title).subtitle(subtitle).activatable(true).build();
    row.set_widget_name(name);
    row.add_prefix(&gtk::Image::from_icon_name(icon));
    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    row
}

/// Starts the conversation the plan makes; `button` waits meanwhile. Those who could not be added are said in the
/// window, once the conversation is open.
fn start(context: &Rc<Context>, plan: Plan, name: String, button: &gtk::Button) {
    button.set_sensitive(false);
    let client = context.client.clone();
    tasks::run(async move { people::start(&client, &plan, &name).await }, glib::clone!(
        #[strong]
        context,
        #[weak]
        button,
        move |result| match result {
            Ok(started) => {
                context.open(started.conversation);
                for (person, error) in started.not_added {
                    // Translators: a toast: {name} is a person, {reason} why the server did not add them (they are
                    // banned from this conversation).
                    context.window.toast(&fill(tr("Could not add {name}: {reason}"), &[("name", &person.name), ("reason", &tr(&vox_core::talk_api::participants::not_added_because(&error)))]));
                }
            }
            Err(error) => {
                button.set_sensitive(true);
                context.toast(&vox_core::failure::say(vox_core::failure::Action::StartConversation, &error));
            }
        }
    ));
}

/// Naming a group conversation, with who will be added to it (none, for a group without people).
fn group_page(context: &Rc<Context>, picker: &Rc<PeoplePicker>, members: Vec<Person>) -> adw::NavigationPage {
    // Translators: the field of a new group conversation's name.
    let name = adw::EntryRow::builder().title(tr("Name")).text(people::group_name(&members)).build();
    let naming = adw::PreferencesGroup::new();
    naming.add(&name);
    let page = adw::PreferencesPage::new();
    page.add(&naming);
    if !members.is_empty() {
        let listed = adw::PreferencesGroup::builder().title(tr("Participants")).build();
        for member in &members {
            let row = adw::ActionRow::builder().title(glib::markup_escape_text(&member.name)).subtitle(glib::markup_escape_text(member.detail())).build();
            row.add_prefix(&picker.avatar(member, 32));
            listed.add(&row);
        }
        page.add(&listed);
    }
    let create = gtk::Button::builder().label(tr("Create Group")).css_classes(["suggested-action", "pill"]).halign(gtk::Align::Center).build();
    let footer = adw::PreferencesGroup::new();
    footer.add(&create);
    page.add(&footer);
    create.set_sensitive(!name.text().trim().is_empty());
    name.connect_changed(glib::clone!(
        #[weak]
        create,
        move |row| create.set_sensitive(!row.text().trim().is_empty())
    ));
    let plan = Plan::Group { members };
    let go = Rc::new(glib::clone!(
        #[strong]
        context,
        #[weak]
        name,
        #[weak]
        create,
        move || {
            if create.is_sensitive() {
                start(&context, plan.clone(), name.text().to_string(), &create);
            }
        }
    ));
    create.connect_clicked(glib::clone!(
        #[strong]
        go,
        move |_| go()
    ));
    name.connect_entry_activated(move |_| go());

    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&page));
    let navigation_page = adw::NavigationPage::builder().title(tr("New Group")).child(&view).build();
    navigation_page.connect_shown(glib::clone!(
        #[weak]
        name,
        move |_| {
            name.grab_focus();
        }
    ));
    navigation_page
}

/// Open conversations (listed for the account), with a search, each joined with a click.
fn open_page(context: &Rc<Context>) -> adw::NavigationPage {
    let entry = gtk::SearchEntry::builder().placeholder_text(tr("Search open conversations")).search_delay(250).hexpand(true).build();
    let results = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).valign(gtk::Align::Start).build();
    let status = adw::StatusPage::builder().icon_name("network-workgroup-symbolic").title(tr("No Open Conversations")).vexpand(true).build();
    let stack = gtk::Stack::new();
    stack.add_named(&gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&results).vexpand(true).build(), Some("results"));
    stack.add_named(&status, Some("status"));
    let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).margin_top(12).margin_start(12).margin_end(12).build();
    column.append(&entry);
    column.append(&stack);

    // Each search has a number: an answer to one replaced since is dropped.
    let searches = Rc::new(Cell::new(0u64));
    entry.connect_search_changed(glib::clone!(
        #[strong]
        context,
        #[weak]
        results,
        #[weak]
        stack,
        #[weak]
        status,
        move |entry| {
            searches.set(searches.get() + 1);
            let mine = searches.get();
            let term = entry.text().trim().to_string();
            let client = context.client.clone();
            let searches = searches.clone();
            tasks::run(async move { client.open_conversations(&term).await }, glib::clone!(
                #[strong]
                context,
                #[weak]
                results,
                #[weak]
                stack,
                #[weak]
                status,
                move |result| {
                    if searches.get() != mine {
                        return;
                    }
                    while let Some(child) = results.first_child() {
                        results.remove(&child);
                    }
                    match result {
                        Ok(found) if !found.is_empty() => {
                            for conversation in found {
                                results.append(&open_row(&context, conversation));
                            }
                            stack.set_visible_child_name("results");
                        }
                        Ok(_) => {
                            status.set_title(tr("No Open Conversations"));
                            status.set_description(Some(tr("None here is open to everyone, or none matches.")));
                            stack.set_visible_child_name("status");
                        }
                        Err(error) => {
                            // Translators: the open conversations could not be listed.
                            status.set_title(tr("Cannot List Them"));
                            status.set_description(Some(&vox_core::failure::briefly(&error)));
                            stack.set_visible_child_name("status");
                        }
                    }
                }
            ));
        }
    ));
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        results,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| {
            if matches!(key, gtk::gdk::Key::Down | gtk::gdk::Key::KP_Down) {
                if let Some(first) = results.row_at_index(0) {
                    first.grab_focus();
                    return glib::Propagation::Stop;
                }
            }
            glib::Propagation::Proceed
        }
    ));
    entry.add_controller(keys);
    results.connect_keynav_failed(glib::clone!(
        #[weak]
        entry,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, direction| {
            if direction == gtk::DirectionType::Up {
                entry.grab_focus();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }
    ));

    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&column));
    let page = adw::NavigationPage::builder().title(tr("Open Conversations")).child(&view).build();
    page.connect_shown(glib::clone!(
        #[weak]
        entry,
        move |_| {
            entry.grab_focus();
        }
    ));
    // The first list, before anything is typed.
    entry.emit_by_name::<()>("search-changed", &[]);
    page
}

/// An open conversation: its avatar, name and description, joined on activation.
fn open_row(context: &Rc<Context>, conversation: Conversation) -> adw::ActionRow {
    let about = conversation.description.lines().next().unwrap_or_default().trim().to_string();
    let about = if !about.is_empty() {
        about
    } else if conversation.kind == ConversationType::Public {
        // Translators: under an open conversation without a description: public ones take guests with a link, group
        // ones only the server's users.
        tr("Public conversation").to_string()
    } else {
        tr("Group conversation").to_string()
    };
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(&conversation.display_name))
        .subtitle(glib::markup_escape_text(&about))
        .activatable(true)
        .build();
    let avatar = adw::Avatar::new(32, Some(&conversation.display_name), true);
    context.window.load_conversation_avatar(&conversation, &avatar);
    row.add_prefix(&avatar);
    // Translators: beside an open conversation one is not in: choosing it joins it.
    let join = gtk::Label::builder().label(tr("Join")).css_classes(["dim-label"]).build();
    row.add_suffix(&join);
    let token = conversation.token.clone();
    row.connect_activated(glib::clone!(
        #[strong]
        context,
        move |row| {
            row.set_sensitive(false);
            let (client, token) = (context.client.clone(), token.clone());
            tasks::run(async move { people::join_open(&client, &token).await }, glib::clone!(
                #[strong]
                context,
                #[weak]
                row,
                move |result| match result {
                    Ok(conversation) => context.open(conversation),
                    Err(error) => {
                        row.set_sensitive(true);
                        context.toast(&vox_core::failure::say(vox_core::failure::Action::OpenConversation, &error));
                    }
                }
            ));
        }
    ));
    row
}
