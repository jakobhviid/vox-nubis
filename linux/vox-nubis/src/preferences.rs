//! Preferences (DESIGN.md, "Sign-in and preferences"): the account, notifications, sounds, messages, calls and
//! privacy. It opens with the focus on the first setting, never on Sign Out, which asks first (`Window::sign_out`).

use crate::window::Window;
use adw::prelude::*;
use gtk::glib;
use std::rc::Rc;

const SOUND_CHOICES: [(vox_core::sounds::SoundChoice, &str); 3] = [
    (vox_core::sounds::SoundChoice::Always, "Always"),
    (vox_core::sounds::SoundChoice::UnlessDoNotDisturb, "Unless Do Not Disturb"),
    (vox_core::sounds::SoundChoice::Never, "Never"),
];
/// The noise suppressors, while noise suppression is on; off is `off` (`vox_linux::store::Settings`).
const NOISE_CHOICES: [(&str, &str); 2] = [("rnnoise", "RNNoise"), ("webrtc", "WebRTC (with echo cancellation)")];

pub fn show(window: &Rc<Window>) {
    let dialog = adw::PreferencesDialog::new();
    let page = adw::PreferencesPage::builder().title("General").icon_name("preferences-system-symbolic").build();

    let account = adw::PreferencesGroup::builder().title("Account").build();
    if let Some(session) = window.session() {
        let row = adw::ActionRow::builder().title(&session.account.display_name).subtitle(&session.account.server).build();
        let sign_out = gtk::Button::builder().label("Sign Out…").valign(gtk::Align::Center).css_classes(["destructive-action"]).action_name("app.sign-out").build();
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
    let login = adw::SwitchRow::builder().title("Start at Login").subtitle("In the background, with the window hidden").active(settings.start_at_login).build();
    login.connect_active_notify(glib::clone!(
        #[weak]
        window,
        #[weak]
        background,
        move |row| {
            let enabled = row.is_active();
            let mut settings = window.store.settings();
            if settings.start_at_login == enabled {
                return;
            }
            settings.start_at_login = enabled;
            let _ = window.store.save_settings(&settings);
            // Started hidden, it must stay when its window is closed.
            if enabled {
                background.set_active(true);
            }
            window.apply_start_at_login(enabled);
        }
    ));
    background.connect_active_notify(glib::clone!(
        #[weak]
        login,
        move |background| {
            if !background.is_active() {
                login.set_active(false);
            }
        }
    ));
    notifications.add(&login);
    page.add(&notifications);

    let sounds = adw::PreferencesGroup::builder().title("Sounds").description("From the desktop's sound theme").build();
    for (title, current, keep) in [
        ("New Messages", settings.message_sound.clone(), (|settings: &mut vox_linux::store::Settings, key: String| settings.message_sound = key) as fn(&mut vox_linux::store::Settings, String)),
        ("Incoming Calls", settings.call_sound.clone(), |settings: &mut vox_linux::store::Settings, key: String| settings.call_sound = key),
    ] {
        let row = adw::ComboRow::builder().title(title).model(&gtk::StringList::new(&SOUND_CHOICES.map(|(_, label)| label))).build();
        let chosen = vox_core::sounds::SoundChoice::parse(&current);
        row.set_selected(SOUND_CHOICES.iter().position(|(choice, _)| *choice == chosen).unwrap_or(1) as u32);
        row.connect_selected_notify(glib::clone!(
            #[weak]
            window,
            move |row| {
                let choice = SOUND_CHOICES.get(row.selected() as usize).map_or(vox_core::sounds::SoundChoice::default(), |(choice, _)| *choice);
                let mut settings = window.store.settings();
                keep(&mut settings, choice.key().to_string());
                let _ = window.store.save_settings(&settings);
            }
        ));
        sounds.add(&row);
    }
    page.add(&sounds);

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
    let local = adw::SwitchRow::builder()
        .title("Look Up Link Previews Here")
        .subtitle("Where the server has no preview, this computer visits the link to make one, without your account")
        .active(settings.local_link_previews)
        .build();
    local.connect_active_notify(glib::clone!(
        #[weak]
        window,
        move |row| {
            let mut settings = window.store.settings();
            settings.local_link_previews = row.is_active();
            let _ = window.store.save_settings(&settings);
        }
    ));
    messages.add(&local);
    page.add(&messages);

    let calls = adw::PreferencesGroup::builder().title("Calls").build();
    let suppressing = settings.noise_suppression_on();
    let noise = adw::SwitchRow::builder().title("Noise Suppression").subtitle("Cleans the microphone before it is sent").active(suppressing).build();
    let labels: Vec<&str> = NOISE_CHOICES.iter().map(|(_, label)| *label).collect();
    let suppressor = adw::ComboRow::builder().title("Noise Suppressor").model(&gtk::StringList::new(&labels)).sensitive(suppressing).build();
    suppressor.set_selected(NOISE_CHOICES.iter().position(|(key, _)| *key == settings.noise_suppression).unwrap_or(0) as u32);
    let chosen = |row: &adw::ComboRow| NOISE_CHOICES.get(row.selected() as usize).map(|(key, _)| key.to_string()).unwrap_or_else(|| "rnnoise".into());
    noise.connect_active_notify(glib::clone!(
        #[weak]
        window,
        #[weak]
        suppressor,
        move |row| {
            suppressor.set_sensitive(row.is_active());
            let mut settings = window.store.settings();
            settings.noise_suppression = if row.is_active() { chosen(&suppressor) } else { "off".into() };
            let _ = window.store.save_settings(&settings);
        }
    ));
    suppressor.connect_selected_notify(glib::clone!(
        #[weak]
        window,
        move |row| {
            let mut settings = window.store.settings();
            settings.noise_suppression = chosen(row);
            let _ = window.store.save_settings(&settings);
        }
    ));
    calls.add(&noise);
    calls.add(&suppressor);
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
    if let Some(privacy) = privacy_group(window) {
        page.add(&privacy);
    }

    dialog.add(&page);
    dialog.present(Some(&window.window));
    // The first setting has the focus, so Space or Enter right away changes nothing that cannot be undone.
    dialog.set_focus(Some(&notify));
}

/// Privacy: the account's own Talk settings, the same on every device, each both ways as Talk has it (sharing one's
/// read status, or typing, is also seeing the others').
fn privacy_group(window: &Rc<Window>) -> Option<adw::PreferencesGroup> {
    use vox_core::talk_api::settings::TalkSetting;
    let talk = window.session()?.talk();
    let group = adw::PreferencesGroup::builder().title("Privacy").build();
    let mut any = false;
    for (feature, title, subtitle, private, setting) in [
        ("chat-read-status", "Share Read Status", "And see when others have read your messages", talk.chat.read_privacy_private, TalkSetting::ReadPrivacyPrivate as fn(bool) -> TalkSetting),
        ("typing-privacy", "Share When You Are Typing", "And see when others are typing", talk.chat.typing_privacy_private, TalkSetting::TypingPrivacyPrivate),
    ] {
        if !talk.has(feature) {
            continue;
        }
        any = true;
        let row = adw::SwitchRow::builder().title(title).subtitle(subtitle).active(!private).build();
        row.connect_active_notify(glib::clone!(
            #[weak]
            window,
            move |row| {
                let Some(session) = window.session() else { return };
                let (client, shared) = (session.client.clone(), row.is_active());
                crate::tasks::run(async move { client.set_talk_setting(setting(!shared)).await }, glib::clone!(
                    #[weak]
                    window,
                    #[weak]
                    row,
                    move |result| {
                        // The capabilities carry the setting: fetched again, so the app follows it.
                        window.refresh_capabilities();
                        if let Err(error) = result {
                            window.toast(&format!("Cannot change this setting: {error}"));
                            row.set_active(!shared);
                        }
                    }
                ));
            }
        ));
        group.add(&row);
    }
    any.then_some(group)
}
