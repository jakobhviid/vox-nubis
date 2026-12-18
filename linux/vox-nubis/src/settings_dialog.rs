//! A conversation's settings (DESIGN.md, "The main window"): its name, description, read-only state and message
//! expiration, and its participants, for moderators; what everyone may see, for the others.

use crate::tasks;
use crate::window::Window;
use crate::util;
use adw::prelude::*;
use gtk::glib;
use std::rc::Rc;
use crate::people_picker::{Mode, Options, PeoplePicker};
use vox_core::talk_api::capabilities::TalkCapabilities;
use vox_core::talk_api::conversations::Conversation;
use vox_core::talk_api::participants::ParticipantSource;
use vox_core::talk_api::Client;

/// Message expiration choices, in seconds.
const EXPIRATIONS: [(&str, u64); 6] = [("Off", 0), ("1 hour", 3600), ("8 hours", 8 * 3600), ("1 day", 86_400), ("1 week", 7 * 86_400), ("4 weeks", 28 * 86_400)];

fn after<T: Send + 'static>(window: &Rc<Window>, work: impl std::future::Future<Output = vox_core::talk_api::Result<T>> + Send + 'static) {
    tasks::run(work, glib::clone!(
        #[weak]
        window,
        move |result| {
            if let Err(error) = result {
                window.toast(&error.to_string());
            }
            window.refresh();
        }
    ));
}

pub fn show(window: &Rc<Window>, client: Client, conversation: &Conversation, own_user: &str, parent: Option<&gtk::Widget>) {
    let dialog = adw::PreferencesDialog::builder().title(&conversation.display_name).build();
    let page = adw::PreferencesPage::new();
    let token = conversation.token.clone();
    let moderator = conversation.participant_type.is_moderator();

    let general = adw::PreferencesGroup::builder().title("Conversation").build();
    let name = adw::EntryRow::builder().title("Name").text(&conversation.name).show_apply_button(true).sensitive(moderator).build();
    name.connect_apply(glib::clone!(
        #[weak]
        window,
        #[strong]
        client,
        #[strong]
        token,
        move |row| {
            let (client, token, text) = (client.clone(), token.clone(), row.text().to_string());
            after(&window, async move { client.rename_conversation(&token, &text).await });
        }
    ));
    general.add(&name);
    let description = adw::EntryRow::builder().title("Description").text(&conversation.description).show_apply_button(true).sensitive(moderator).build();
    description.connect_apply(glib::clone!(
        #[weak]
        window,
        #[strong]
        client,
        #[strong]
        token,
        move |row| {
            let (client, token, text) = (client.clone(), token.clone(), row.text().to_string());
            after(&window, async move { client.set_description(&token, &text).await });
        }
    ));
    general.add(&description);
    if moderator {
        let read_only = adw::SwitchRow::builder().title("Read-Only").subtitle("Nobody can write until it is turned off").active(conversation.read_only == 1).build();
        read_only.connect_active_notify(glib::clone!(
            #[weak]
            window,
            #[strong]
            client,
            #[strong]
            token,
            move |row| {
                let (client, token, active) = (client.clone(), token.clone(), row.is_active());
                after(&window, async move { client.set_read_only(&token, active).await });
            }
        ));
        general.add(&read_only);
        let labels: Vec<&str> = EXPIRATIONS.iter().map(|(label, _)| *label).collect();
        let expiration = adw::ComboRow::builder().title("Message Expiration").subtitle("Messages disappear after this long").model(&gtk::StringList::new(&labels)).build();
        let current = EXPIRATIONS.iter().position(|(_, seconds)| *seconds as i64 == conversation.message_expiration).unwrap_or(0);
        expiration.set_selected(current as u32);
        expiration.connect_selected_notify(glib::clone!(
            #[weak]
            window,
            #[strong]
            client,
            #[strong]
            token,
            move |row| {
                let seconds = EXPIRATIONS.get(row.selected() as usize).map(|(_, seconds)| *seconds).unwrap_or(0);
                let (client, token) = (client.clone(), token.clone());
                after(&window, async move { client.set_message_expiration(&token, seconds).await });
            }
        ));
        general.add(&expiration);
    }
    page.add(&general);

    let mut picker = std::rc::Weak::new();
    if moderator {
        if let Some(session) = window.session() {
            let adder = adding_participants(window, &dialog, &client, &token, &session.talk());
            adder.hide_person(ParticipantSource::Users, own_user);
            let adding = adw::PreferencesGroup::builder().title("Add Participants").build();
            adding.add(&adder.widget());
            page.add(&adding);
            picker = Rc::downgrade(&adder);
            // The picker's handlers hold it weakly: the dialog keeps it while it shows.
            let keep = std::cell::RefCell::new(Some(adder));
            dialog.connect_closed(move |_| {
                keep.take();
            });
        }
    }
    let people = adw::PreferencesGroup::builder().title("Participants").build();
    page.add(&people);
    let list_client = client.clone();
    let list_token = token.clone();
    let own_user = own_user.to_string();
    tasks::run(async move { list_client.participants(&list_token, false).await }, glib::clone!(
        #[weak]
        window,
        #[weak]
        people,
        #[strong]
        client,
        #[strong]
        token,
        move |result| {
            let Ok(participants) = result else { return };
            // Those already in are not offered.
            if let Some(picker) = picker.upgrade() {
                for participant in &participants {
                    if let Some(source) = ParticipantSource::from_actor_type(&participant.actor_type) {
                        // An email guest's id is a hash; the address is what the picker offers.
                        let id = participant.invited_actor_id.as_deref().filter(|_| source == ParticipantSource::Emails).unwrap_or(&participant.actor_id);
                        picker.hide_person(source, id);
                    }
                }
            }
            for participant in vox_core::participants::ordered(&participants) {
                let role = if participant.participant_type.is_moderator() { "Moderator" } else { "" };
                let row = adw::ActionRow::builder().title(glib::markup_escape_text(&participant.display_name)).subtitle(role).build();
                row.add_prefix(&adw::Avatar::new(32, Some(&participant.display_name), true));
                let is_self = participant.actor_type == "users" && participant.actor_id == own_user;
                if moderator && !is_self {
                    let remove = gtk::Button::builder().icon_name("user-trash-symbolic").tooltip_text("Remove").valign(gtk::Align::Center).css_classes(["flat"]).build();
                    let attendee = participant.attendee_id;
                    remove.connect_clicked(glib::clone!(
                        #[weak]
                        window,
                        #[weak]
                        row,
                        #[strong]
                        client,
                        #[strong]
                        token,
                        move |_| {
                            row.set_visible(false);
                            let (client, token) = (client.clone(), token.clone());
                            after(&window, async move { client.remove_attendee(&token, attendee).await });
                        }
                    ));
                    row.add_suffix(&remove);
                }
                people.add(&row);
            }
        }
    ));

    if conversation.can_delete_conversation {
        let danger = adw::PreferencesGroup::new();
        let delete = util::button_row(adw::ButtonRow::builder().title("Delete Conversation").build(), "destructive-action");
        delete.connect_activated(glib::clone!(
            #[weak]
            window,
            #[weak]
            dialog,
            #[strong]
            client,
            #[strong]
            token,
            move |_| {
                let confirm = adw::AlertDialog::new(Some("Delete Conversation?"), Some("It is deleted for everyone, with its messages."));
                confirm.add_responses(&[("cancel", "Cancel"), ("delete", "Delete")]);
                confirm.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
                confirm.connect_response(Some("delete"), glib::clone!(
                    #[weak]
                    window,
                    #[weak]
                    dialog,
                    #[strong]
                    client,
                    #[strong]
                    token,
                    move |_, _| {
                        let (client, token) = (client.clone(), token.clone());
                        after(&window, async move { client.delete_conversation(&token).await });
                        dialog.close();
                    }
                ));
                confirm.present(Some(&dialog));
            }
        ));
        danger.add(&delete);
        page.add(&danger);
    }
    dialog.add(&page);
    dialog.present(parent);
}

/// The people picker for adding participants: each pick is added at once, and said in the dialog.
fn adding_participants(window: &Rc<Window>, dialog: &adw::PreferencesDialog, client: &Client, token: &str, talk: &TalkCapabilities) -> Rc<PeoplePicker> {
    let picker = PeoplePicker::new(client.clone(), talk, Options { item: token.to_string(), mode: Mode::AddAtOnce, suggest_when_empty: false, fill: false });
    let (client, token) = (client.clone(), token.to_string());
    picker.connect_picked(glib::clone!(
        #[weak]
        window,
        #[weak]
        dialog,
        move |person| {
            let (client, token) = (client.clone(), token.clone());
            let name = person.name.clone();
            tasks::run(async move { client.add_participant(&token, &person.id, person.source).await }, glib::clone!(
                #[weak]
                window,
                #[weak]
                dialog,
                move |result| {
                    let said = match result {
                        Ok(_) => format!("{name} added"),
                        Err(error) => format!("Could not add {name}: {error}"),
                    };
                    dialog.add_toast(adw::Toast::new(&said));
                    window.refresh();
                }
            ));
        }
    ));
    picker
}
