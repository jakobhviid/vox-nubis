//! Preferences (DESIGN.md, "Sign-in and preferences"): the account, notifications and calls.

use crate::window::Window;
use adw::prelude::*;
use gtk::glib;
use std::rc::Rc;

const NOISE_CHOICES: [(&str, &str); 3] = [("rnnoise", "RNNoise"), ("webrtc", "WebRTC (with echo cancellation)"), ("platform", "The system's own")];

pub fn show(window: &Rc<Window>) {
    let dialog = adw::PreferencesDialog::new();
    let page = adw::PreferencesPage::builder().title("General").icon_name("preferences-system-symbolic").build();

    let account = adw::PreferencesGroup::builder().title("Account").build();
    if let Some(session) = window.session() {
        let row = adw::ActionRow::builder().title(&session.account.display_name).subtitle(&session.account.server).build();
        let sign_out = gtk::Button::builder().label("Sign Out").valign(gtk::Align::Center).css_classes(["destructive-action"]).action_name("app.sign-out").build();
        row.add_suffix(&sign_out);
        account.add(&row);
    }
    page.add(&account);
    if let Some(certificates) = crate::certificates::preferences_group(window) {
        page.add(&certificates);
    }

    let settings = window.store.settings();
    let notifications = adw::PreferencesGroup::builder().title("Notifications").build();
    let notify = adw::SwitchRow::builder().title("Show Notifications").subtitle("For new messages in conversations you are not reading").active(settings.notifications).build();
    notify.connect_active_notify(glib::clone!(
        #[weak]
        window,
        move |row| {
            let mut settings = window.store.settings();
            settings.notifications = row.is_active();
            let _ = window.store.save_settings(&settings);
        }
    ));
    notifications.add(&notify);
    let background = adw::SwitchRow::builder().title("Run in Background").subtitle("Keep notifications and calls coming when the window is closed").active(settings.run_in_background).build();
    background.connect_active_notify(glib::clone!(
        #[weak]
        window,
        move |row| {
            let mut settings = window.store.settings();
            settings.run_in_background = row.is_active();
            let _ = window.store.save_settings(&settings);
            window.set_background(row.is_active());
        }
    ));
    notifications.add(&background);
    page.add(&notifications);

    let messages = adw::PreferencesGroup::builder().title("Messages").build();
    let smaller = adw::SwitchRow::builder()
        .title("Send Pictures Smaller")
        .subtitle("Large photos are resized and sent without their location and other details")
        .active(settings.send_smaller_pictures)
        .build();
    smaller.connect_active_notify(glib::clone!(
        #[weak]
        window,
        move |row| {
            let mut settings = window.store.settings();
            settings.send_smaller_pictures = row.is_active();
            let _ = window.store.save_settings(&settings);
        }
    ));
    messages.add(&smaller);
    page.add(&messages);

    let calls = adw::PreferencesGroup::builder().title("Calls").build();
    let labels: Vec<&str> = NOISE_CHOICES.iter().map(|(_, label)| *label).collect();
    let noise = adw::ComboRow::builder().title("Noise Suppression").subtitle("Cleans the microphone before it is sent").model(&gtk::StringList::new(&labels)).build();
    noise.set_selected(NOISE_CHOICES.iter().position(|(key, _)| *key == settings.noise_suppression).unwrap_or(0) as u32);
    noise.connect_selected_notify(glib::clone!(
        #[weak]
        window,
        move |row| {
            let mut settings = window.store.settings();
            settings.noise_suppression = NOISE_CHOICES.get(row.selected() as usize).map(|(key, _)| key.to_string()).unwrap_or_else(|| "rnnoise".into());
            let _ = window.store.save_settings(&settings);
        }
    ));
    calls.add(&noise);
    use vox_linux::media::DeviceKind;
    for (title, kind) in [("Microphone", DeviceKind::Microphone), ("Speakers", DeviceKind::Speakers), ("Camera", DeviceKind::Camera)] {
        let names: Vec<String> = std::iter::once("System Default".to_string()).chain(vox_linux::media::devices(kind).into_iter().map(|device| device.name)).collect();
        let labels: Vec<&str> = names.iter().map(String::as_str).collect();
        let current = match kind {
            DeviceKind::Microphone => settings.microphone.clone(),
            DeviceKind::Speakers => settings.speakers.clone(),
            DeviceKind::Camera => settings.camera.clone(),
        };
        let row = adw::ComboRow::builder().title(title).model(&gtk::StringList::new(&labels)).build();
        row.set_selected(names.iter().position(|name| *name == current).unwrap_or(0) as u32);
        row.connect_selected_notify(glib::clone!(
            #[weak]
            window,
            move |row| {
                let chosen = if row.selected() == 0 { String::new() } else { names.get(row.selected() as usize).cloned().unwrap_or_default() };
                let mut settings = window.store.settings();
                match kind {
                    DeviceKind::Microphone => settings.microphone = chosen,
                    DeviceKind::Speakers => settings.speakers = chosen,
                    DeviceKind::Camera => settings.camera = chosen,
                }
                let _ = window.store.save_settings(&settings);
            }
        ));
        calls.add(&row);
    }
    page.add(&calls);

    dialog.add(&page);
    dialog.present(Some(&window.window));
}
