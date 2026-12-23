//! Preferences (DESIGN.md, "Sign-in and preferences"): a window with a sidebar of pages beside them, as Verso's and
//! GNOME Settings have it: Account (the account and Sign Out, the trusted certificates), General (running in the
//! background, messages), Notifications (with the sounds), Calls, Appearance (the app icon, and the top bar icon's
//! group) and Privacy (the account's own Talk settings). A page with nothing to show in this build is left out of the
//! sidebar. It opens on Account with the focus in the sidebar, never on Sign Out, which asks first
//! (`Window::sign_out`). One at a time: asked again, the open one comes to the front.

use crate::window::Window;
use adw::prelude::*;
use gtk::glib;
use std::cell::RefCell;
use std::rc::Rc;
use vox_core::product::AppIcon;
use vox_core::i18n::{fill, to_translate, tr};

const SOUND_CHOICES: [(vox_core::sounds::SoundChoice, &str); 3] = [
    // Translators: when a sound plays for new messages or incoming calls, in Preferences: always, unless one's status
    // is Do Not Disturb, or never.
    (vox_core::sounds::SoundChoice::Always, to_translate("Always")),
    (vox_core::sounds::SoundChoice::UnlessDoNotDisturb, to_translate("Unless Do Not Disturb")),
    (vox_core::sounds::SoundChoice::Never, to_translate("Never")),
];
/// The noise suppressors, while noise suppression is on; off is `off` (`vox_linux::store::Settings`).
/// The noise suppressors: RNNoise, and with Google's audio processing module built in, its echo cancellation before
/// RNNoise.
fn noise_choices() -> &'static [(&'static str, &'static str)] {
    // Translators: a noise suppressor in Preferences: RNNoise is its name; echo cancellation removes the speakers'
    // sound from the microphone.
    const CHOICES: [(&str, &str); 2] = [("rnnoise", "RNNoise"), ("webrtc", to_translate("RNNoise and Echo Cancellation"))];
    if vox_call::audio::APM_BUILT_IN { &CHOICES } else { &CHOICES[..1] }
}

thread_local! {
    /// The Preferences window while it is open, and where its toasts show.
    static OPEN: RefCell<glib::WeakRef<adw::Window>> = RefCell::new(glib::WeakRef::new());
    static TOASTS: RefCell<glib::WeakRef<adw::ToastOverlay>> = RefCell::new(glib::WeakRef::new());
    static PAGES: RefCell<glib::WeakRef<gtk::ListBox>> = RefCell::new(glib::WeakRef::new());
}

/// A brief message in the Preferences window while it is open, else in the main window.
fn toast(window: &Window, message: &str) {
    match TOASTS.with_borrow(glib::WeakRef::upgrade) {
        Some(toasts) => toasts.add_toast(adw::Toast::new(message)),
        None => window.toast(message),
    }
}

/// A page in the sidebar: its id, title and icon.
struct Entry {
    id: &'static str,
    title: &'static str,
    icon: &'static str,
}

// Translators: the pages of Preferences, in its sidebar.
const ACCOUNT: Entry = Entry { id: "account", title: to_translate("Account"), icon: "avatar-default-symbolic" };
const GENERAL: Entry = Entry { id: "general", title: to_translate("General"), icon: "preferences-system-symbolic" };
const NOTIFICATIONS: Entry = Entry { id: "notifications", title: to_translate("Notifications"), icon: "preferences-system-notifications-symbolic" };
const CALLS: Entry = Entry { id: "calls", title: to_translate("Calls"), icon: "call-start-symbolic" };
const APPEARANCE: Entry = Entry { id: "appearance", title: to_translate("Appearance"), icon: "preferences-desktop-appearance-symbolic" };
const PRIVACY: Entry = Entry { id: "privacy", title: to_translate("Privacy"), icon: "preferences-system-privacy-symbolic" };

/// The Preferences window, while it is open: Sign Out asks over it.
pub fn open_window() -> Option<adw::Window> {
    OPEN.with_borrow(glib::WeakRef::upgrade)
}

/// Close the Preferences window, if open: signed out, it would show the account that is gone.
pub fn close() {
    if let Some(preferences) = open_window() {
        preferences.close();
    }
}

pub fn show(window: &Rc<Window>) {
    if let Some(open) = open_window() {
        open.present();
        return;
    }
    let mut pages: Vec<(Entry, adw::PreferencesPage)> = vec![(ACCOUNT, account_page(window)), (GENERAL, general_page(window)), (NOTIFICATIONS, notifications_page(window)), (CALLS, calls_page(window))];
    if let Some(page) = appearance_page(window) {
        pages.push((APPEARANCE, page));
    }
    if let Some(page) = privacy_page(window) {
        pages.push((PRIVACY, page));
    }

    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::Browse).css_classes(["navigation-sidebar"]).build();
    let stack = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).build();
    for (entry, page) in &pages {
        let content = gtk::Box::builder().spacing(12).build();
        content.append(&gtk::Image::from_icon_name(entry.icon));
        content.append(&gtk::Label::builder().label(tr(entry.title)).xalign(0.0).build());
        list.append(&gtk::ListBoxRow::builder().child(&content).name(entry.id).build());
        stack.add_titled(page, Some(entry.id), tr(entry.title));
    }

    let sidebar_toolbar = adw::ToolbarView::new();
    sidebar_toolbar.add_top_bar(&adw::HeaderBar::new());
    sidebar_toolbar.set_content(Some(&gtk::ScrolledWindow::builder().child(&list).hscrollbar_policy(gtk::PolicyType::Never).build()));
    let sidebar = adw::NavigationPage::builder().title(tr("Preferences")).child(&sidebar_toolbar).build();
    let content_toolbar = adw::ToolbarView::new();
    content_toolbar.add_top_bar(&adw::HeaderBar::new());
    content_toolbar.set_content(Some(&stack));
    let content = adw::NavigationPage::builder().title(tr(ACCOUNT.title)).child(&content_toolbar).build();
    let split = adw::NavigationSplitView::builder().sidebar(&sidebar).content(&content).min_sidebar_width(200.0).max_sidebar_width(260.0).build();
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&split));
    let preferences = adw::Window::builder()
        .title(tr("Preferences"))
        .default_width(860)
        .default_height(640)
        .transient_for(&window.window)
        .destroy_with_parent(true)
        .content(&toasts)
        .build();
    // The app's own window, so its actions (Sign Out…) and shortcuts (Ctrl+W, Ctrl+Q) reach it.
    if let Some(app) = window.window.application() {
        preferences.set_application(Some(&app));
    }
    let narrow = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 560sp").expect("a valid condition"));
    narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
    preferences.add_breakpoint(narrow);
    // Escape closes it, as it closes a dialog.
    let escape = gtk::ShortcutController::new();
    escape.add_shortcut(gtk::Shortcut::new(gtk::ShortcutTrigger::parse_string("Escape"), Some(gtk::CallbackAction::new(|widget, _| {
        if let Some(preferences) = widget.downcast_ref::<adw::Window>() {
            preferences.close();
        }
        glib::Propagation::Stop
    }))));
    preferences.add_controller(escape);

    list.connect_row_selected(glib::clone!(
        #[weak]
        stack,
        #[weak]
        content,
        #[weak]
        split,
        move |_, row| {
            let Some(row) = row else { return };
            let id = row.widget_name();
            stack.set_visible_child_name(&id);
            if let Some(title) = stack.child_by_name(&id).and_then(|page| stack.page(&page).title()) {
                content.set_title(&title);
            }
            split.set_show_content(true);
        }
    ));
    // Collapsed, the row already chosen opens its page again.
    list.connect_row_activated(glib::clone!(
        #[weak]
        split,
        move |_, _| split.set_show_content(true)
    ));
    // Opening, the content shows Account; collapsed, the sidebar shows first, as GNOME Settings opens.
    if let Some(first) = list.row_at_index(0) {
        list.select_row(Some(&first));
        split.set_show_content(false);
        gtk::prelude::GtkWindowExt::set_focus(&preferences, Some(&first));
    }
    OPEN.with_borrow_mut(|open| open.set(Some(&preferences)));
    TOASTS.with_borrow_mut(|open| open.set(Some(&toasts)));
    PAGES.with_borrow_mut(|open| open.set(Some(&list)));
    preferences.present();
}

/// Preferences open on a page (`general`...), as a toast's button opens the setting it speaks of.
pub fn show_page(window: &Rc<Window>, id: &str) {
    show(window);
    let Some(list) = PAGES.with_borrow(glib::WeakRef::upgrade) else { return };
    let mut index = 0;
    while let Some(row) = list.row_at_index(index) {
        if row.widget_name() == id {
            list.select_row(Some(&row));
            return;
        }
        index += 1;
    }
}

/// Account: who is signed in, with Sign Out…, and the certificates trusted for the server.
fn account_page(window: &Rc<Window>) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    // The page's title says Account; its first group needs no heading of its own.
    let account = adw::PreferencesGroup::new();
    match window.session() {
        Some(session) => {
            let row = adw::ActionRow::builder().title(&session.account.display_name).subtitle(&session.account.server).build();
            let sign_out = gtk::Button::builder().label(tr("Sign Out…")).valign(gtk::Align::Center).css_classes(["destructive-action"]).action_name("app.sign-out").build();
            row.add_suffix(&sign_out);
            account.add(&row);
        }
        None => account.add(&adw::ActionRow::builder().title(tr("Not Signed In")).build()),
    }
    page.add(&account);
    if let Some(certificates) = crate::certificates::preferences_group(window) {
        page.add(&certificates);
    }
    page
}

/// A switch kept in the settings at once: `keep` writes its value into them.
fn setting_switch(window: &Rc<Window>, title: &str, subtitle: &str, active: bool, keep: fn(&mut vox_linux::store::Settings, bool)) -> adw::SwitchRow {
    let row = adw::SwitchRow::builder().title(tr(title)).subtitle(tr(subtitle)).active(active).build();
    row.connect_active_notify(glib::clone!(
        #[weak]
        window,
        move |row| {
            let mut settings = window.store.settings();
            keep(&mut settings, row.is_active());
            let _ = window.store.save_settings(&settings);
        }
    ));
    row
}

/// General: running in the background and at login, and how messages go out and show.
fn general_page(window: &Rc<Window>) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    let settings = window.store.settings();
    // Translators: a group in Preferences: running with the window closed, and starting at login.
    let running = adw::PreferencesGroup::builder().title(tr("Background")).build();
    let background = adw::SwitchRow::builder().title(tr("Run in Background")).subtitle(tr("Keep notifications and calls coming when the window is closed")).active(settings.run_in_background).build();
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
    running.add(&background);
    let login = adw::SwitchRow::builder().title(tr("Start at Login")).subtitle(tr("In the background, with the window hidden")).active(settings.start_at_login).build();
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
    running.add(&login);
    page.add(&running);

    let messages = adw::PreferencesGroup::builder().title(tr("Messages")).build();
    messages.add(&setting_switch(
        window,
        to_translate("Send Pictures Smaller"),
        to_translate("Large photos are resized and sent without their location and other details"),
        settings.send_smaller_pictures,
        |settings, on| settings.send_smaller_pictures = on,
    ));
    messages.add(&setting_switch(
        window,
        // Translators: a switch in Preferences: where the server makes no preview of a link in a message, this
        // computer fetches the page itself.
        to_translate("Look Up Link Previews Here"),
        to_translate("Where the server has no preview, this computer visits the link to make one, without your account"),
        settings.local_link_previews,
        |settings, on| settings.local_link_previews = on,
    ));
    page.add(&messages);
    page.add(&archived_group(window));
    page
}

/// Archived Conversations: whether one comes back to the list when someone writes (Talk's own setting, the same on
/// every device, where the server has it), and what the Archived row's badge counts.
fn archived_group(window: &Rc<Window>) -> adw::PreferencesGroup {
    use vox_core::talk_api::settings::{TalkSetting, Unarchive};
    let group = adw::PreferencesGroup::builder().title(tr("Archived Conversations")).build();
    let current = window.session().and_then(|session| session.talk().unarchive());
    if let Some(current) = current {
        let labels: Vec<&str> = Unarchive::ALL.iter().map(|choice| unarchive_label(*choice)).collect();
        // Translators: a choice in Preferences: whether an archived conversation comes back to the list when a
        // message arrives in it.
        let row = adw::ComboRow::builder().title(tr("Unarchive on New Messages")).subtitle(tr("Brings one back to the list, on every device")).model(&gtk::StringList::new(&labels)).build();
        row.set_selected(Unarchive::ALL.iter().position(|choice| *choice == current).unwrap_or(0) as u32);
        let shown = std::rc::Rc::new(std::cell::Cell::new(current));
        row.connect_selected_notify(glib::clone!(
            #[weak]
            window,
            move |row| {
                let Some(choice) = Unarchive::ALL.get(row.selected() as usize).copied() else { return };
                if choice == shown.get() {
                    return;
                }
                let Some(session) = window.session() else { return };
                let before = shown.replace(choice);
                // Chosen here: the first archive leaves it as it is (`Window::set_archived`).
                let mut settings = window.store.settings();
                let account = session.account.key();
                if !settings.unarchive_chosen.contains(&account) {
                    settings.unarchive_chosen.push(account);
                    let _ = window.store.save_settings(&settings);
                }
                let client = session.client.clone();
                let shown = shown.clone();
                crate::tasks::run(async move { client.set_talk_setting(TalkSetting::Unarchive(choice)).await }, glib::clone!(
                    #[weak]
                    window,
                    #[weak]
                    row,
                    move |result| {
                        window.refresh_capabilities();
                        if let Err(error) = result {
                            toast(&window, &fill(tr("Cannot change this setting: {error}"), &[("error", &error)]));
                            shown.set(before);
                            row.set_selected(Unarchive::ALL.iter().position(|known| *known == before).unwrap_or(0) as u32);
                        }
                    }
                ));
            }
        ));
        group.add(&row);
    }
    let count_all = setting_switch(
        window,
        // Translators: a switch in Preferences: the badge on the list's Archived row counts every archived
        // conversation with unread messages.
        to_translate("Count Every Unread Conversation"),
        to_translate("The Archived badge counts them all, not only mentions, direct messages and calls"),
        window.store.settings().archived_badge_all,
        |settings, on| settings.archived_badge_all = on,
    );
    count_all.connect_active_notify(glib::clone!(
        #[weak]
        window,
        move |_| window.render_list()
    ));
    group.add(&count_all);
    group
}

fn unarchive_label(choice: vox_core::talk_api::settings::Unarchive) -> &'static str {
    use vox_core::talk_api::settings::Unarchive;
    match choice {
        // Translators: the choices of Unarchive on New Messages: never, when one is mentioned, or for any message.
        Unarchive::Never => tr("Off"),
        Unarchive::Mention => tr("Mentions Only"),
        Unarchive::Always => tr("All Messages"),
    }
}

/// Notifications: whether they show, and the sounds for new messages and incoming calls.
fn notifications_page(window: &Rc<Window>) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    let settings = window.store.settings();
    let notifications = adw::PreferencesGroup::new();
    notifications.add(&setting_switch(window, to_translate("Show Notifications"), to_translate("For new messages in conversations you are not reading"), settings.notifications, |settings, on| settings.notifications = on));
    page.add(&notifications);

    let sounds = adw::PreferencesGroup::builder().title(tr("Sounds")).description(tr("From the desktop's sound theme")).build();
    for (title, current, keep) in [
        // Translators: the sounds in Preferences: for new messages and for incoming calls.
        (tr("New Messages"), settings.message_sound.clone(), (|settings: &mut vox_linux::store::Settings, key: String| settings.message_sound = key) as fn(&mut vox_linux::store::Settings, String)),
        (tr("Incoming Calls"), settings.call_sound.clone(), |settings: &mut vox_linux::store::Settings, key: String| settings.call_sound = key),
    ] {
        let row = adw::ComboRow::builder().title(title).model(&gtk::StringList::new(&SOUND_CHOICES.map(|(_, label)| tr(label)))).build();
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
    page
}

/// Calls: noise suppression and push to talk, the microphone, speakers and camera (the same choice as the call
/// window's menus and the sheet before joining), and where the strip of people goes.
fn calls_page(window: &Rc<Window>) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    let settings = window.store.settings();
    let microphone = adw::PreferencesGroup::new();
    let suppressing = settings.noise_suppression_on();
    let noise = adw::SwitchRow::builder().title(tr("Noise Suppression")).subtitle(tr("Cleans the microphone before it is sent")).active(suppressing).build();
    let labels: Vec<&str> = noise_choices().iter().map(|(_, label)| tr(label)).collect();
    // With one suppressor there is nothing to choose, and the row is hidden.
    let suppressor = adw::ComboRow::builder().title(tr("Noise Suppressor")).model(&gtk::StringList::new(&labels)).sensitive(suppressing).visible(labels.len() > 1).build();
    suppressor.set_selected(noise_choices().iter().position(|(key, _)| *key == settings.noise_suppression).unwrap_or(0) as u32);
    let chosen = |row: &adw::ComboRow| noise_choices().get(row.selected() as usize).map(|(key, _)| key.to_string()).unwrap_or_else(|| "rnnoise".into());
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
    microphone.add(&noise);
    microphone.add(&suppressor);
    // Push to talk: Space, as in Talk's web client. Off, Space presses the focused button, as anywhere in GNOME.
    // Translators: a switch in Preferences: while muted in a call, holding the Space key turns the microphone on.
    microphone.add(&setting_switch(window, to_translate("Push to Talk"), to_translate("Hold Space in the call's window to talk while muted"), settings.push_to_talk, |settings, on| settings.push_to_talk = on));
    page.add(&microphone);

    let devices = adw::PreferencesGroup::builder().title(tr("Devices")).build();
    use vox_linux::media::DeviceKind;
    for (title, kind) in [(tr("Microphone"), DeviceKind::Microphone), (tr("Speakers"), DeviceKind::Speakers), (tr("Camera"), DeviceKind::Camera)] {
        let names: Vec<String> = std::iter::once(tr("System Default").to_string()).chain(vox_linux::media::devices(kind).into_iter().map(|device| device.name)).collect();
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
        devices.add(&row);
    }
    page.add(&devices);

    // Where the strip of people goes while a share or a tile is on the stage: the call window's View menu sets it too.
    // Translators: a group in Preferences, Calls: how a call's tiles are laid out.
    let layout = adw::PreferencesGroup::builder().title(tr("Layout")).build();
    let placements = [vox_core::call_layout::StripPlacement::Auto, vox_core::call_layout::StripPlacement::Side, vox_core::call_layout::StripPlacement::Below];
    let strip = adw::ComboRow::builder()
        // Translators: a choice in Preferences: where the row of participants' tiles goes while a shared screen fills
        // the call.
        .title(tr("People Strip"))
        .subtitle(tr("Beside or under a shared screen, on a wide window or a narrow one"))
        .model(&gtk::StringList::new(&[tr("Automatic"), tr("At the Side"), tr("Below")]))
        .build();
    let current = vox_core::call_layout::StripPlacement::parse(&settings.call_strip);
    strip.set_selected(placements.iter().position(|placement| *placement == current).unwrap_or(0) as u32);
    strip.connect_selected_notify(glib::clone!(
        #[weak]
        window,
        move |row| {
            let mut settings = window.store.settings();
            settings.call_strip = placements.get(row.selected() as usize).copied().unwrap_or_default().key().to_string();
            let _ = window.store.save_settings(&settings);
        }
    ));
    layout.add(&strip);
    page.add(&layout);
    page
}

/// Appearance: the app icon (not in a Flatpak, which offers no choice) and the top bar icon. None with neither.
fn appearance_page(window: &Rc<Window>) -> Option<adw::PreferencesPage> {
    let groups: Vec<adw::PreferencesGroup> = [app_icon_group(window), top_bar_icon_group(window)].into_iter().flatten().collect();
    if groups.is_empty() {
        return None;
    }
    let page = adw::PreferencesPage::new();
    for group in &groups {
        page.add(group);
    }
    Some(page)
}

/// The top bar icon's settings, under App Icon: the "Top Bar Icon" group the top bar icon's module builds.
fn top_bar_icon_group(window: &Rc<Window>) -> Option<adw::PreferencesGroup> {
    Some(crate::tray::preferences_group(window))
}

/// App Icon: a choice for the desktop's light style and one for its dark style, as Verso's App Icon has them, each of
/// the four drawings by its icon and its name, side by side (two by two where the window is narrow: by day over by
/// night), the chosen one ringed in the accent colour, as GNOME Settings shows its styles. A choice is named in the
/// launcher entry at once where its style is the desktop's (`crate::app_icon`); GNOME Shell keeps a running app's icon
/// until it starts again, and the app grid its own until the next login, where KDE Plasma's launcher and task manager
/// show it at once. None in a Flatpak.
fn app_icon_group(window: &Rc<Window>) -> Option<adw::PreferencesGroup> {
    if !crate::app_icon::offered() {
        return None;
    }
    // Named as each desktop names its places. KDE Plasma's launcher and task manager read the entry again at once.
    let description = if crate::util::on_plasma() {
        // Translators: the description of App Icon in Preferences, on KDE Plasma.
        tr("Vox Nubis's icon in the application launcher, the task manager and its windows, one for a light colour scheme and one for a dark one. A new one shows at once.")
    } else {
        // Translators: the description of App Icon in Preferences, on GNOME.
        tr("Vox Nubis's icon in the dash, the window switcher, the app grid and its windows, one for the desktop's light style and one for its dark style. A new one shows in the dash and the window switcher once Vox Nubis starts again, and in the app grid from the next login.")
    };
    let group = adw::PreferencesGroup::builder().title(tr("App Icon")).description(description).build();
    let styles = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(18).build();
    // Translators: the app icons in Preferences: one for the desktop's light style, one for its dark style.
    for (dark, style) in [(false, tr("Light Style")), (true, tr("Dark Style"))] {
        let heading = gtk::Label::builder().label(style).xalign(0.0).css_classes(["heading"]).build();
        // By day and by night, a pair each, side by side or, where the window is narrow, one over the other.
        let choices = gtk::FlowBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .homogeneous(true)
            .min_children_per_line(1)
            .max_children_per_line(2)
            .column_spacing(6)
            .row_spacing(6)
            .build();
        let mut first: Option<gtk::ToggleButton> = None;
        for pair in AppIcon::ALL.chunks(2) {
            let pair_box = gtk::Box::builder().spacing(6).homogeneous(true).build();
            for &icon in pair {
                let (name, time) = app_icon_label(icon);
                let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).build();
                content.append(&gtk::Image::builder().icon_name(icon.icon_name()).pixel_size(64).margin_bottom(4).build());
                content.append(&gtk::Label::new(Some(name)));
                content.append(&gtk::Label::builder().label(time).css_classes(["caption", "dim-label"]).build());
                let button = gtk::ToggleButton::builder().child(&content).active(crate::app_icon::chosen(dark) == icon).css_classes(["flat", "app-icon-choice"]).build();
                // Translators: what a screen reader says for an app icon's button in Preferences: Light Style: On a
                // Tile, By Day.
                button.update_property(&[gtk::accessible::Property::Label(&fill(tr("{style}: {name}, {time}"), &[("style", &style), ("name", &name), ("time", &time)]))]);
                match &first {
                    Some(first) => button.set_group(Some(first)),
                    None => first = Some(button.clone()),
                }
                button.connect_toggled(glib::clone!(
                    #[weak]
                    window,
                    move |button| {
                        if !button.is_active() || crate::app_icon::chosen(dark) == icon {
                            return;
                        }
                        if let Err(error) = crate::app_icon::choose(&window.store, dark, icon) {
                            toast(&window, &fill(tr("Cannot keep the app icon: {error}"), &[("error", &error)]));
                        }
                    }
                ));
                pair_box.append(&button);
            }
            // The buttons take the focus, not the box's child around them.
            let child = gtk::FlowBoxChild::builder().child(&pair_box).focusable(false).build();
            choices.append(&child);
        }
        let style_box = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).build();
        style_box.append(&heading);
        style_box.append(&choices);
        styles.append(&style_box);
    }
    group.add(&styles);
    Some(group)
}

/// A drawing's name in App Icon, and the time of day it is drawn for.
fn app_icon_label(icon: AppIcon) -> (&'static str, &'static str) {
    match icon {
        // Translators: the app icons in Preferences: the cloud on a rounded square (a tile) or alone, drawn by day or
        // by night.
        AppIcon::Tile => (tr("On a Tile"), tr("By Day")),
        AppIcon::Cloud => (tr("Without a Tile"), tr("By Day")),
        AppIcon::TileNight => (tr("On a Tile"), tr("By Night")),
        AppIcon::CloudNight => (tr("Without a Tile"), tr("By Night")),
    }
}

/// Privacy: the account's own Talk settings, the same on every device, each both ways as Talk has it (sharing one's
/// read status, or typing, is also seeing the others'). None where the server has neither, or none is signed in.
fn privacy_page(window: &Rc<Window>) -> Option<adw::PreferencesPage> {
    use vox_core::talk_api::settings::TalkSetting;
    let talk = window.session()?.talk();
    let group = adw::PreferencesGroup::builder().description(tr("Your account's settings in Talk, the same on every device.")).build();
    let mut any = false;
    for (feature, title, subtitle, private, setting) in [
        // Translators: switches in Preferences, Privacy: sharing one's own read status, or typing, is also seeing the
        // others'.
        ("chat-read-status", tr("Share Read Status"), tr("And see when others have read your messages"), talk.chat.read_privacy_private, TalkSetting::ReadPrivacyPrivate as fn(bool) -> TalkSetting),
        ("typing-privacy", tr("Share When You Are Typing"), tr("And see when others are typing"), talk.chat.typing_privacy_private, TalkSetting::TypingPrivacyPrivate),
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
                            toast(&window, &fill(tr("Cannot change this setting: {error}"), &[("error", &error)]));
                            row.set_active(!shared);
                        }
                    }
                ));
            }
        ));
        group.add(&row);
    }
    if !any {
        return None;
    }
    let page = adw::PreferencesPage::new();
    page.add(&group);
    Some(page)
}
