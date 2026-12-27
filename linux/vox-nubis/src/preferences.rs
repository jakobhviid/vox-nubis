//! Preferences (DESIGN.md, "Sign-in and preferences"): a window with a sidebar of pages beside them, as Verso's and
//! GNOME Settings have it: Account (the account and Sign Out, the trusted certificates), General (running in the
//! background, messages), Notifications (with the sounds), Calls, Appearance (the app icon, and the top bar icon's
//! group), Privacy (the account's own Talk settings, and forgetting what Go To learned) and AI Agents
//! (`crate::agents_page`). A page with nothing to show in this build is left out of the sidebar. It opens on Account
//! with the focus in the sidebar, never on Sign Out, which asks first (`Window::sign_out`). One at a time: asked
//! again, the open one comes to the front.
//!
//! Every row Go To finds is named by its id in `vox_core::settings_rows`, which also gives its title, so the two
//! cannot drift apart (`every_row_is_in_the_catalog_and_back`). `show_row` opens the window at one: its page, scrolled
//! to it, focused and lit for two seconds.

use crate::window::Window;
use adw::prelude::*;
use gtk::glib;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;
use vox_core::i18n::{fill, to_translate, tr};
use vox_core::product::AppIcon;
use vox_core::settings_rows::{Page, Platform, SettingId, SettingRow, Shown};

const SOUND_CHOICES: [(vox_core::sounds::SoundChoice, &str); 3] = [
    // Translators: when a sound plays for new messages or incoming calls, in Preferences: always, unless one's status
    // is Do Not Disturb, or never.
    (vox_core::sounds::SoundChoice::Always, to_translate("Always")),
    (vox_core::sounds::SoundChoice::UnlessDoNotDisturb, to_translate("Unless Do Not Disturb")),
    (vox_core::sounds::SoundChoice::Never, to_translate("Never")),
];
thread_local! {
    /// The Preferences window while it is open, and where its toasts show.
    static OPEN: RefCell<glib::WeakRef<adw::Window>> = RefCell::new(glib::WeakRef::new());
    static TOASTS: RefCell<glib::WeakRef<adw::ToastOverlay>> = RefCell::new(glib::WeakRef::new());
    static PAGES: RefCell<glib::WeakRef<gtk::ListBox>> = RefCell::new(glib::WeakRef::new());
    static STACK: RefCell<glib::WeakRef<gtk::Stack>> = RefCell::new(glib::WeakRef::new());
    /// The row lit last (`highlight`), and which lighting it was, so an older one's timers leave a newer one alone.
    static FOUND: RefCell<glib::WeakRef<gtk::Widget>> = RefCell::new(glib::WeakRef::new());
    static FOUND_COUNT: Cell<u64> = const { Cell::new(0) };
}

/// A brief message in the Preferences window while it is open, else in the main window.
pub fn toast(window: &Window, message: &str) {
    match TOASTS.with_borrow(glib::WeakRef::upgrade) {
        Some(toasts) => toasts.add_toast(adw::Toast::new(message)),
        None => window.toast(message),
    }
}

/// A page's icon in the sidebar; its id and title are the catalog's (`Page`).
fn icon(page: Page) -> &'static str {
    match page {
        Page::Account => "avatar-default-symbolic",
        Page::General => "preferences-system-symbolic",
        Page::Notifications => "preferences-system-notifications-symbolic",
        Page::Calls => "call-start-symbolic",
        Page::Appearance => "preferences-desktop-appearance-symbolic",
        Page::Privacy => "preferences-system-privacy-symbolic",
        Page::Agents => "applications-science-symbolic",
    }
}

/// A setting's title, as its row shows it on this desktop.
pub fn title(id: SettingId) -> &'static str {
    SettingRow::of(id).title(crate::util::on_plasma())
}

/// A row Go To finds: titled and named by its setting's id, so `show_row` finds it. A `SettingId::...` is written in
/// this file, `tray.rs` and `certificates.rs` only where it names a row, which the test below counts on.
pub fn searchable<W: IsA<adw::PreferencesRow> + IsA<gtk::Widget>>(row: W, id: SettingId) -> W {
    row.set_title(title(id));
    row.set_widget_name(id.key());
    row
}

/// A group Go To finds as one setting (App Icon, Trusted Certificates), titled and named as `searchable` does.
pub fn searchable_group(group: &adw::PreferencesGroup, id: SettingId) {
    group.set_title(title(id));
    group.set_widget_name(id.key());
}

/// Whether a setting's row shows now, on Linux and with what the window knows: Go To lists only these. Each follows
/// the condition its page is built with.
pub fn shows(window: &Window, id: SettingId) -> bool {
    let row = SettingRow::of(id);
    row.is_on(Platform::Linux)
        && match row.shown {
            Shown::Always => true,
            Shown::SignedIn => window.session().is_some(),
            Shown::TrustedCertificates => window.session().is_some_and(|session| !session.client.trust().certificates().is_empty()),
            Shown::AppIconChoice => crate::app_icon::offered(),
            // Any account's server: one value for all (`vox_core::unified`).
            Shown::UnarchiveSetting => window.drivers().iter().any(|driver| driver.session().is_some_and(|session| session.talk().unarchive().is_some())),
            Shown::TalkFeature(feature) => window.drivers().iter().any(|driver| driver.session().is_some_and(|session| session.talk().has(feature))),
            Shown::SpellChecker => crate::spelling::available(),
        }
}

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
    let mut pages: Vec<(Page, adw::PreferencesPage)> = vec![(Page::Account, account_page(window)), (Page::General, general_page(window)), (Page::Notifications, notifications_page(window)), (Page::Calls, calls_page(window))];
    if let Some(page) = appearance_page(window) {
        pages.push((Page::Appearance, page));
    }
    pages.push((Page::Privacy, privacy_page(window)));
    pages.push((Page::Agents, crate::agents_page::page(window)));

    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::Browse).css_classes(["navigation-sidebar"]).build();
    let stack = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).build();
    for (entry, page) in &pages {
        let content = gtk::Box::builder().spacing(12).build();
        content.append(&gtk::Image::from_icon_name(icon(*entry)));
        content.append(&gtk::Label::builder().label(entry.title()).xalign(0.0).build());
        list.append(&gtk::ListBoxRow::builder().child(&content).name(entry.key()).build());
        stack.add_titled(page, Some(entry.key()), entry.title());
    }

    let sidebar_toolbar = adw::ToolbarView::new();
    sidebar_toolbar.add_top_bar(&adw::HeaderBar::new());
    sidebar_toolbar.set_content(Some(&gtk::ScrolledWindow::builder().child(&list).hscrollbar_policy(gtk::PolicyType::Never).build()));
    let sidebar = adw::NavigationPage::builder().title(tr("Preferences")).child(&sidebar_toolbar).build();
    let content_toolbar = adw::ToolbarView::new();
    content_toolbar.add_top_bar(&adw::HeaderBar::new());
    content_toolbar.set_content(Some(&stack));
    let content = adw::NavigationPage::builder().title(Page::Account.title()).child(&content_toolbar).build();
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
    STACK.with_borrow_mut(|open| open.set(Some(&stack)));
    preferences.present();
    follow_talk_settings(window, &stack);
}

/// Talk's settings for all as the servers have them now: a value changed elsewhere (Talk Web, a phone) is not in the
/// capabilities each account last fetched, so they are fetched again as Preferences opens, and the pages showing them
/// (General's Unarchive on New Messages, Privacy) are made again where a value differs from what they show.
fn follow_talk_settings(window: &Rc<Window>, stack: &gtk::Stack) {
    let before = talk_for_all(window);
    let drivers = window.drivers();
    crate::tasks::run(
        async move {
            for driver in drivers {
                driver.capabilities_now().await;
            }
        },
        glib::clone!(
            #[weak]
            window,
            #[weak]
            stack,
            move |()| {
                if talk_for_all(&window) == before {
                    return;
                }
                for (page, made) in [(Page::General, general_page(&window)), (Page::Privacy, privacy_page(&window))] {
                    let Some(old) = stack.child_by_name(page.key()) else { continue };
                    let shown = stack.visible_child_name().as_deref() == Some(page.key());
                    stack.remove(&old);
                    stack.add_titled(&made, Some(page.key()), page.title());
                    if shown {
                        stack.set_visible_child_name(page.key());
                    }
                }
            }
        ),
    );
}

/// A setting an AI agent changed (`set_setting`, `vox_core::mcp::act::SETTABLE`), kept already: where Preferences is
/// open, its row shows the value kept, and its own handler applies it as a click there would (the list drawn again for
/// the Archived badge). Closed, the next opening reads the file.
pub fn follow_agent(key: &str, settings: &vox_linux::store::Settings) {
    let Some(stack) = STACK.with_borrow(glib::WeakRef::upgrade) else { return };
    let placements = [vox_core::call_layout::StripPlacement::Auto, vox_core::call_layout::StripPlacement::Side, vox_core::call_layout::StripPlacement::Below];
    let (id, on, selected) = match key {
        "sendSmallerPictures" => (SettingId::SendPicturesSmaller, Some(settings.send_smaller_pictures), None),
        "archivedBadgeAll" => (SettingId::CountEveryUnread, Some(settings.archived_badge_all), None),
        "pushToTalk" => (SettingId::PushToTalk, Some(settings.push_to_talk), None),
        "echoCancellation" => (SettingId::EchoCancellation, Some(settings.echo_cancellation), None),
        "callStrip" => {
            let current = vox_core::call_layout::StripPlacement::parse(&settings.call_strip);
            (SettingId::PeopleStrip, None, Some(placements.iter().position(|placement| *placement == current).unwrap_or(0) as u32))
        }
        _ => return,
    };
    let Some(row) = named(&stack.clone().upcast(), id.key()) else { return };
    if let (Some(on), Some(switch)) = (on, row.downcast_ref::<adw::SwitchRow>()) {
        switch.set_active(on);
    }
    if let (Some(selected), Some(combo)) = (selected, row.downcast_ref::<adw::ComboRow>()) {
        combo.set_selected(selected);
    }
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

/// Preferences open at a setting's row, as Go To opens a setting found by name (`app.preferences-row`): its page,
/// scrolled to it, focused, and lit for two seconds, whether the window was open or not. The setting is never changed
/// here: the person sees it in its place. A row that does not show now (a server without the setting) opens its page.
pub fn show_row(window: &Rc<Window>, id: SettingId) {
    let page = SettingRow::of(id).page;
    show_page(window, page.key());
    if !shows(window, id) {
        return;
    }
    let Some(stack) = STACK.with_borrow(glib::WeakRef::upgrade) else { return };
    let Some(target) = stack.child_by_name(page.key()).and_then(|page| named(&page, id.key())) else { return };
    let Some(preferences) = open_window() else { return };
    // A page just shown, or a window just opened, is laid out a frame or two later: wait for it, a second at most.
    let frames = Cell::new(0);
    target.add_tick_callback(move |target, _| {
        frames.set(frames.get() + 1);
        if !(target.is_mapped() && target.height() > 0) && frames.get() < 60 {
            return glib::ControlFlow::Continue;
        }
        gtk::prelude::GtkWindowExt::set_focus(&preferences, Some(&focus_target(target)));
        scroll_into_view(target);
        highlight(target);
        glib::ControlFlow::Break
    });
}

/// The widget inside `parent` named `name` (a row named by `searchable`).
fn named(parent: &gtk::Widget, name: &str) -> Option<gtk::Widget> {
    first_descendant(parent, &|widget| widget.widget_name() == name)
}

/// The first widget under `parent`, depth first, that `wanted` takes.
fn first_descendant(parent: &gtk::Widget, wanted: &dyn Fn(&gtk::Widget) -> bool) -> Option<gtk::Widget> {
    let mut child = parent.first_child();
    while let Some(current) = child {
        if wanted(&current) {
            return Some(current);
        }
        if let Some(found) = first_descendant(&current, wanted) {
            return Some(found);
        }
        child = current.next_sibling();
    }
    None
}

/// What takes the focus for a found row: a switch or a choice itself, so Space or Enter works it; the account's row
/// its Sign Out… button, which asks first; a group its checked choice (App Icon) or its first row (Trusted
/// Certificates, never a Remove button).
fn focus_target(target: &gtk::Widget) -> gtk::Widget {
    if let Some(row) = target.downcast_ref::<gtk::ListBoxRow>() {
        if row.is_activatable() {
            return target.clone();
        }
        return first_descendant(target, &|widget| widget.is::<gtk::Button>()).unwrap_or_else(|| target.clone());
    }
    first_descendant(target, &|widget| widget.downcast_ref::<gtk::ToggleButton>().is_some_and(gtk::ToggleButton::is_active))
        .or_else(|| first_descendant(target, &|widget| widget.is::<gtk::ListBoxRow>()))
        .unwrap_or_else(|| target.clone())
}

/// Scrolls the page so all of `target` shows, with a little room around it, or its top where it is taller than the
/// page. At once, without motion.
fn scroll_into_view(target: &gtk::Widget) {
    let Some(scrolled) = target.ancestor(gtk::ScrolledWindow::static_type()).and_downcast::<gtk::ScrolledWindow>() else { return };
    let Some(viewport) = scrolled.child() else { return };
    let Some(bounds) = target.compute_bounds(&viewport) else { return };
    let adjustment = scrolled.vadjustment();
    let room = 24.0;
    let (top, bottom, page) = (f64::from(bounds.y()), f64::from(bounds.y() + bounds.height()), adjustment.page_size());
    let shift = if top < room || bottom - top > page - 2.0 * room {
        top - room
    } else if bottom > page - room {
        bottom - page + room
    } else {
        0.0
    };
    adjustment.set_value(adjustment.value() + shift);
}

/// Lights `target` in the accent colour for two seconds, then lets it fade (style.css, `setting-found`). A row lit
/// before goes out at once.
fn highlight(target: &gtk::Widget) {
    if let Some(before) = FOUND.with_borrow(glib::WeakRef::upgrade) {
        before.remove_css_class("setting-found");
        before.remove_css_class("setting-found-fade");
    }
    let count = FOUND_COUNT.get() + 1;
    FOUND_COUNT.set(count);
    FOUND.with_borrow_mut(|found| found.set(Some(target)));
    target.add_css_class("setting-found-fade");
    target.add_css_class("setting-found");
    let weak = target.downgrade();
    glib::timeout_add_local_once(Duration::from_secs(2), move || {
        let Some(target) = weak.upgrade().filter(|_| FOUND_COUNT.get() == count) else { return };
        target.remove_css_class("setting-found");
        // The fade's transition stays until it has run, then the row is as before.
        glib::timeout_add_local_once(Duration::from_millis(800), move || {
            if FOUND_COUNT.get() == count {
                target.remove_css_class("setting-found-fade");
            }
        });
    });
}

/// Account: who is signed in, with Sign Out…, and the certificates trusted for the server. With more than one account
/// (SPEC.md, "More than one account"), each account is a row opening its own settings (its label and colour, its
/// lasting status, Remove Account…); Add Account… follows them.
fn account_page(window: &Rc<Window>) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    // The page's title says Account; its first group needs no heading of its own.
    let account = adw::PreferencesGroup::new();
    let entries = window.entries();
    let kept = window.store.accounts();
    match window.session() {
        Some(session) if entries.len() < 2 => {
            // Found as Sign Out… (its title is the account's name), which takes the focus then.
            let row = adw::ActionRow::builder().title(&session.account.display_name).subtitle(&session.account.server).name(SettingId::SignOut.key()).build();
            let sign_out = gtk::Button::builder().label(tr("Sign Out…")).valign(gtk::Align::Center).css_classes(["destructive-action"]).action_name("app.sign-out").build();
            row.add_suffix(&sign_out);
            account.add(&row);
        }
        Some(_) => {
            for entry in &entries {
                let Some(key) = entry.driver.account_key() else { continue };
                let Some(kept) = kept.iter().find(|account| account.key() == key.as_str()) else { continue };
                let label = window.label_of(&key);
                // An account the server signed out says so beneath its name, with the way back, as the account menu
                // and the Mac's Settings do.
                let needs_sign_in = window.needs_sign_in(&key);
                let subtitle = if needs_sign_in { vox_core::statuses::Own::SignInNeeded.line() } else { kept.server.clone() };
                let row = adw::ActionRow::builder().title(&kept.display_name).subtitle(&subtitle).activatable(true).build();
                if needs_sign_in {
                    // Translators: Preferences, Account: the button beside an account the server signed out, which
                    // signs in to it again.
                    let sign_in = gtk::Button::builder().label(tr("Sign In…")).valign(gtk::Align::Center).css_classes(["suggested-action"]).action_name("app.sign-in-again").action_target(&key.as_str().to_variant()).build();
                    row.add_suffix(&sign_in);
                }
                let pill = crate::util::account_pill();
                crate::util::show_account_pill(&pill, label.colour.map(|colour| (label.text.as_str(), colour)));
                if label.colour.is_none() && !label.is_empty() {
                    row.add_suffix(&gtk::Label::builder().label(&label.text).css_classes(["dim-label"]).valign(gtk::Align::Center).build());
                }
                row.add_suffix(&pill);
                row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
                let (weak, key) = (Rc::downgrade(window), key.clone());
                row.connect_activated(move |_| {
                    if let Some(window) = weak.upgrade() {
                        account_dialog(&window, &key);
                    }
                });
                account.add(&row);
            }
        }
        None => account.add(&adw::ActionRow::builder().title(tr("Not Signed In")).build()),
    }
    if window.session().is_some() {
        // Translators: the row in Preferences that signs in to one more account beside those signed in.
        let add = adw::ButtonRow::builder().title(tr("Add Account…")).start_icon_name("list-add-symbolic").action_name("app.add-account").build();
        account.add(&add);
    }
    page.add(&account);
    if window.session().is_some() {
        // Translators: a group in Preferences, Account, over how one's status goes to every account.
        let status = adw::PreferencesGroup::builder().title(tr("Status")).build();
        let in_call = searchable(
            adw::SwitchRow::builder()
                // Translators: the line under In a Call on Every Account in Preferences, Account.
                .subtitle(tr("While you are in a call on one account, your other accounts show In a call too, and get their earlier status back after."))
                .active(window.store.settings().in_call_for_all)
                .build(),
            SettingId::InCallForAll,
        );
        in_call.connect_active_notify(glib::clone!(
            #[weak]
            window,
            move |row| {
                let mut settings = window.store.settings();
                settings.in_call_for_all = row.is_active();
                let _ = window.store.save_settings(&settings);
                window.app.set_in_call_for_all(row.is_active());
            }
        ));
        status.add(&in_call);
        page.add(&status);
    }
    if let Some(certificates) = crate::certificates::preferences_group(window) {
        page.add(&certificates);
    }
    page
}

/// Preferences open at an account's own settings (the account menu's accounts).
pub fn show_account(window: &Rc<Window>, key: &vox_core::store::AccountKey) {
    show_page(window, Page::Account.key());
    if window.entries().len() > 1 {
        account_dialog(window, key);
    }
}

/// One account's settings (SPEC.md, "More than one account"), over Preferences: its label, which may be left empty,
/// and its optional colour; its lasting status, which the status for all leaves alone; and Remove Account…. Each is
/// kept as it is changed.
fn account_dialog(window: &Rc<Window>, key: &vox_core::store::AccountKey) {
    let Some(kept) = window.store.accounts().into_iter().find(|account| account.key() == key.as_str()) else { return };
    let dialog = adw::PreferencesDialog::builder().title(&kept.display_name).build();
    let page = adw::PreferencesPage::new();
    let settings = window.store.settings().account(key.as_str());
    let shown = window.label_of(key);

    // Translators: the group of an account's label and colour in its settings.
    let labelling = adw::PreferencesGroup::builder()
        .title(tr("Label"))
        // Translators: under an account's label settings.
        .description(tr("Shown beside its conversations, in notifications and where you write, so you can tell your accounts apart. Leave it empty for the account you use most."))
        .build();
    // Translators: the field of an account's label.
    let text = adw::EntryRow::builder().title(tr("Label")).text(&shown.text).show_apply_button(true).build();
    let colour_on = adw::SwitchRow::builder().title(tr("Colour")).active(settings.colour().is_some()).build();
    let colours: Vec<vox_core::accounts::LabelColour> = vox_core::accounts::LabelColour::all().collect();
    let names: Vec<&str> = colours.iter().map(|colour| colour.words()).collect();
    let colour = adw::ComboRow::builder().title(tr("Colour")).model(&gtk::StringList::new(&names)).visible(settings.colour().is_some()).build();
    if let Some(chosen) = settings.colour() {
        colour.set_selected(colours.iter().position(|known| *known == chosen).unwrap_or(0) as u32);
    }
    labelling.add(&text);
    labelling.add(&colour_on);
    labelling.add(&colour);
    page.add(&labelling);
    let keep = {
        let (weak, key) = (Rc::downgrade(window), key.clone());
        move |change: &dyn Fn(&mut vox_core::accounts::AccountSettings)| {
            let Some(window) = weak.upgrade() else { return };
            let mut settings = window.store.settings();
            settings.change_account(key.as_str(), |own| change(own));
            let _ = window.store.save_settings(&settings);
            window.relabel();
        }
    };
    let keep = Rc::new(keep);
    text.connect_apply(glib::clone!(
        #[strong]
        keep,
        move |row| {
            let typed = row.text().trim().to_string();
            keep(&|own| own.label = Some(typed.clone()));
        }
    ));
    colour_on.connect_active_notify(glib::clone!(
        #[strong]
        keep,
        #[weak]
        colour,
        #[weak]
        window,
        move |row| {
            colour.set_visible(row.is_active());
            if !row.is_active() {
                keep(&|own| own.colour = None);
                return;
            }
            // The colour offered: one no other account has.
            let taken: Vec<vox_core::accounts::LabelColour> = window.labels().iter().filter_map(|(_, label)| label.colour).collect();
            let offered = vox_core::accounts::LabelColour::offered(&taken);
            let all: Vec<vox_core::accounts::LabelColour> = vox_core::accounts::LabelColour::all().collect();
            colour.set_selected(all.iter().position(|known| *known == offered).unwrap_or(0) as u32);
            keep(&|own| own.colour = Some(offered.key().to_string()));
        }
    ));
    colour.connect_selected_notify(glib::clone!(
        #[strong]
        keep,
        #[weak]
        colour_on,
        move |row| {
            let all: Vec<vox_core::accounts::LabelColour> = vox_core::accounts::LabelColour::all().collect();
            if let Some(chosen) = all.get(row.selected() as usize).filter(|_| colour_on.is_active()) {
                let key = chosen.key().to_string();
                keep(&|own| own.colour = Some(key.clone()));
            }
        }
    ));

    // Translators: the group of an account's lasting status in its settings.
    let status_group = adw::PreferencesGroup::builder()
        .title(tr("Status"))
        // Translators: under an account's status setting.
        .description(tr("A status set for all your accounts leaves this one alone while it keeps a status of its own."))
        .build();
    let choices: Vec<Option<vox_core::talk_api::user_status::StatusType>> = std::iter::once(None).chain(vox_core::accounts::STATUS_OVERRIDES.into_iter().map(Some)).collect();
    let words: Vec<&str> = choices.iter().map(|choice| choice.map_or(vox_core::accounts::same_as_others(), vox_core::statuses::words)).collect();
    let status = adw::ComboRow::builder().title(tr("Status")).model(&gtk::StringList::new(&words)).build();
    status.set_selected(choices.iter().position(|choice| *choice == settings.status_override()).unwrap_or(0) as u32);
    status_group.add(&status);
    page.add(&status_group);
    status.connect_selected_notify(glib::clone!(
        #[strong]
        keep,
        #[weak]
        window,
        #[strong]
        key,
        move |row| {
            let chosen = choices.get(row.selected() as usize).copied().flatten();
            keep(&|own| own.set_status_override(chosen));
            window.app.set_status_override(&key, chosen);
            // Its own status goes to it now; the status for all reaches it again once it has none.
            if let Some(status) = chosen {
                let app = window.app.clone();
                let action = vox_core::store::Action::SetStatus { account: key.clone(), status };
                crate::tasks::run(async move { app.act_and_wait(person(), action).await.map(|_| ()) }, glib::clone!(
                    #[weak]
                    window,
                    move |result| {
                        if let Err(error) = result {
                            window.toast(&vox_core::failure::say(vox_core::failure::Action::SetPresence, &error));
                        }
                    }
                ));
            }
        }
    ));

    let leaving = adw::PreferencesGroup::new();
    // Translators: the button that removes one of several accounts from this computer, asking first.
    let remove = crate::util::button_row(adw::ButtonRow::builder().title(tr("Remove Account…")).build(), "destructive-action");
    remove.connect_activated(glib::clone!(
        #[weak]
        window,
        #[weak]
        dialog,
        #[strong]
        key,
        move |_| {
            dialog.close();
            window.ask_to_remove_account(&key);
        }
    ));
    leaving.add(&remove);
    page.add(&leaving);
    dialog.add(&page);
    let parent = open_window().map(|preferences| preferences.upcast::<gtk::Widget>()).unwrap_or_else(|| window.window.clone().upcast());
    dialog.present(Some(&parent));
}

/// A switch kept in the settings at once: `keep` writes its value into them.
fn setting_switch(window: &Rc<Window>, id: SettingId, subtitle: &str, active: bool, keep: fn(&mut vox_linux::store::Settings, bool)) -> adw::SwitchRow {
    let row = searchable(adw::SwitchRow::builder().subtitle(tr(subtitle)).active(active).build(), id);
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
    let background = searchable(adw::SwitchRow::builder().subtitle(tr("Keep notifications and calls coming when the window is closed")).active(settings.run_in_background).build(), SettingId::RunInBackground);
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
    let login = searchable(adw::SwitchRow::builder().subtitle(tr("In the background, with the window hidden")).active(settings.start_at_login).build(), SettingId::StartAtLogin);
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
        SettingId::SendPicturesSmaller,
        to_translate("Large photos are resized and sent without their location and other details"),
        settings.send_smaller_pictures,
        |settings, on| settings.send_smaller_pictures = on,
    ));
    messages.add(&setting_switch(
        window,
        SettingId::LinkPreviews,
        to_translate("Where the server has no preview, this computer visits the link to make one, without your account"),
        settings.local_link_previews,
        |settings, on| settings.local_link_previews = on,
    ));
    if crate::spelling::available() {
        // Translators: under Check Spelling in Preferences; the message field is where a message is typed.
        let spelling = searchable(adw::SwitchRow::builder().subtitle(tr("Underline misspelt words in the message field, with corrections in its menu")).active(settings.check_spelling).build(), SettingId::CheckSpelling);
        spelling.connect_active_notify(glib::clone!(
            #[weak]
            window,
            move |row| {
                let mut settings = window.store.settings();
                settings.check_spelling = row.is_active();
                let _ = window.store.save_settings(&settings);
                if let Some(view) = window.open_view() {
                    view.set_spell_checking(row.is_active());
                }
            }
        ));
        messages.add(&spelling);
    }
    page.add(&messages);
    page.add(&archived_group(window));
    page
}

/// Archived Conversations: whether one comes back to the list when someone writes (Talk's own setting, the same on
/// every device, where the server has it), and what the Archived badge on the list's filter counts.
fn archived_group(window: &Rc<Window>) -> adw::PreferencesGroup {
    use vox_core::talk_api::settings::{TalkSetting, Unarchive};
    let group = adw::PreferencesGroup::builder().title(tr("Archived Conversations")).build();
    // The app's value, for every account whose server has it (`vox_core::unified`).
    let (values, labelled) = talk_for_all(window);
    let current = values.unarchive.filter(|_| labelled.iter().any(|(_, each)| each.unarchive.is_some()));
    if let Some(current) = current {
        let labels: Vec<&str> = Unarchive::ALL.iter().map(|choice| unarchive_label(*choice)).collect();
        let subtitle = with_differs(tr("Brings one back to the list, on every device"), &vox_core::unified::differs(&values, &labelled).unarchive);
        let row = searchable(adw::ComboRow::builder().subtitle(subtitle).model(&gtk::StringList::new(&labels)).build(), SettingId::UnarchiveOnNewMessages);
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
                if window.session().is_none() {
                    return;
                }
                let before = shown.replace(choice);
                // Chosen here, for every account: the first archive leaves it as it is (`Window::set_archived`), and
                // it is the app's value an added account takes.
                let mut settings = window.store.settings();
                for account in window.drivers().iter().filter_map(vox_core::driver::AccountDriver::account_key) {
                    if !settings.unarchive_chosen.iter().any(|chosen| chosen == account.as_str()) {
                        settings.unarchive_chosen.push(account.to_string());
                    }
                }
                settings.talk.remember(&TalkSetting::Unarchive(choice));
                let _ = window.store.save_settings(&settings);
                let app = window.driver().app();
                let shown = shown.clone();
                crate::tasks::run(async move { app.set_talk_setting(person(), TalkSetting::Unarchive(choice), None).await }, glib::clone!(
                    #[weak]
                    window,
                    #[weak]
                    row,
                    move |outcome| {
                        window.refresh_capabilities();
                        // The accounts it failed for are named, with more than one.
                        if let Some(words) = outcome.say(vox_core::failure::Action::ChangePreference, &window.labels()) {
                            toast(&window, &words);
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
        SettingId::CountEveryUnread,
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
    notifications.add(&setting_switch(window, SettingId::ShowNotifications, to_translate("For new messages in conversations you are not reading"), settings.notifications, |settings, on| settings.notifications = on));
    page.add(&notifications);

    let sounds = adw::PreferencesGroup::builder().title(vox_core::settings_rows::SOUNDS.title(false)).build();
    for (id, current, keep) in [
        (SettingId::MessageSound, settings.message_sound.clone(), (|settings: &mut vox_linux::store::Settings, key: String| settings.message_sound = key) as fn(&mut vox_linux::store::Settings, String)),
        (SettingId::CallSound, settings.call_sound.clone(), |settings: &mut vox_linux::store::Settings, key: String| settings.call_sound = key),
    ] {
        let row = searchable(adw::ComboRow::builder().model(&gtk::StringList::new(&SOUND_CHOICES.map(|(_, label)| tr(label)))).build(), id);
        if id == SettingId::MessageSound {
            row.set_subtitle(tr("From the desktop's sound theme"));
        }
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
    ringtone_rows(window, &sounds);
    page.add(&sounds);
    page
}

/// The Ringtone row (SPEC.md, "Sounds"): the sound theme's ring (the default), Vox Nubis's own tones, and the sound
/// file imported, if any, with a Play button that plays the chosen one once; and the row that imports a sound file
/// (Choose a Sound…, GNOME's file chooser, the portal's in a sandbox) or removes it.
fn ringtone_rows(window: &Rc<Window>, group: &adw::PreferencesGroup) {
    use vox_core::ringtones::{OwnTone, Ringtone};
    let row = searchable(adw::ComboRow::new(), SettingId::Ringtone);
    // Translators: Play and Stop on the Ringtone row in Preferences: plays the chosen ringtone once.
    let play = gtk::Button::builder().icon_name("media-playback-start-symbolic").tooltip_text(tr("Play")).valign(gtk::Align::Center).css_classes(["flat"]).build();
    row.add_suffix(&play);
    // Translators: the row in Preferences, Notifications, for a sound file of one's own as the ringtone.
    let own = adw::ActionRow::builder().title(tr("Sound File")).build();
    // Translators: the button that opens the file chooser for a ringtone of one's own.
    let choose = gtk::Button::builder().label(tr("Choose a Sound…")).valign(gtk::Align::Center).build();
    // Translators: the tooltip of the button that removes the sound file chosen as a ringtone.
    let remove = gtk::Button::builder().icon_name("user-trash-symbolic").tooltip_text(tr("Remove Sound File")).valign(gtk::Align::Center).css_classes(["flat"]).build();
    own.add_suffix(&choose);
    own.add_suffix(&remove);
    group.add(&row);
    group.add(&own);

    // The choices the row lists, in its order; `filling` while the list is rebuilt, so it is not taken as a choice.
    let choices: Rc<RefCell<Vec<Ringtone>>> = Rc::default();
    let filling = Rc::new(Cell::new(false));
    let preview: Rc<RefCell<Option<crate::sounds::Preview>>> = Rc::default();
    let stop_preview = {
        let (preview, play) = (preview.clone(), play.clone());
        Rc::new(move || {
            preview.borrow_mut().take();
            play.set_icon_name("media-playback-start-symbolic");
            play.set_tooltip_text(Some(tr("Play")));
        })
    };
    let fill = {
        let (window, row, own, remove, choices, filling, stop_preview) = (window.clone(), row.clone(), own.clone(), remove.clone(), choices.clone(), filling.clone(), stop_preview.clone());
        Rc::new(move || {
            stop_preview();
            let imported = vox_core::ringtones::imported(&window.store.data_folder());
            let mut listed = vec![Ringtone::SoundTheme];
            listed.extend(OwnTone::ALL.map(Ringtone::Own));
            // Translators: the first choice of Ringtone in Preferences: the ring of the desktop's sound theme.
            let mut labels: Vec<String> = vec![tr("From the Sound Theme").to_string()];
            labels.extend(OwnTone::ALL.map(|tone| tone.name().to_string()));
            if let Some(path) = &imported {
                listed.push(Ringtone::Imported);
                labels.push(vox_core::ringtones::imported_name(path));
            }
            // Translators: under Sound File in Preferences when none is chosen: what may be chosen.
            own.set_subtitle(&imported.as_deref().map_or_else(|| tr("A sound of your own, at most 30 seconds long").to_string(), vox_core::ringtones::imported_name));
            remove.set_visible(imported.is_some());
            let chosen = vox_core::ringtones::resolve(&Ringtone::parse(&window.store.settings().ringtone), Platform::Linux, |tone| listed.contains(tone)).tone;
            filling.set(true);
            row.set_model(Some(&gtk::StringList::new(&labels.iter().map(String::as_str).collect::<Vec<_>>())));
            row.set_selected(listed.iter().position(|tone| *tone == chosen).unwrap_or(0) as u32);
            filling.set(false);
            *choices.borrow_mut() = listed;
        })
    };
    fill();
    row.connect_selected_notify(glib::clone!(
        #[weak]
        window,
        #[strong]
        choices,
        #[strong]
        filling,
        #[strong]
        stop_preview,
        move |row| {
            if filling.get() {
                return;
            }
            stop_preview();
            let Some(tone) = choices.borrow().get(row.selected() as usize).cloned() else { return };
            let mut settings = window.store.settings();
            // The sound theme's is the default: kept as such, so it follows the default.
            settings.ringtone = if tone == Ringtone::SoundTheme { String::new() } else { tone.key() };
            let _ = window.store.save_settings(&settings);
        }
    ));
    play.connect_clicked(glib::clone!(
        #[weak]
        window,
        #[weak]
        row,
        #[strong]
        choices,
        #[strong]
        preview,
        #[strong]
        stop_preview,
        move |play| {
            if preview.borrow().is_some() {
                return stop_preview();
            }
            let Some(tone) = choices.borrow().get(row.selected() as usize).cloned() else { return };
            let Some(started) = crate::sounds::Preview::start(&tone, &window.store) else {
                return toast(&window, tr("This ringtone cannot be played"));
            };
            *preview.borrow_mut() = Some(started);
            play.set_icon_name("media-playback-stop-symbolic");
            play.set_tooltip_text(Some(tr("Stop")));
            // Back to Play once it ends: asked a few times a second, only while it plays.
            glib::timeout_add_local(Duration::from_millis(250), glib::clone!(
                #[strong]
                preview,
                #[strong]
                stop_preview,
                move || {
                    let ended = match preview.borrow().as_ref() {
                        Some(playing) => playing.ended(),
                        None => return glib::ControlFlow::Break,
                    };
                    if ended {
                        stop_preview();
                        return glib::ControlFlow::Break;
                    }
                    glib::ControlFlow::Continue
                }
            ));
        }
    ));
    // Closing Preferences stops it.
    row.connect_unrealize(glib::clone!(
        #[strong]
        stop_preview,
        move |_| stop_preview()
    ));
    choose.connect_clicked(glib::clone!(
        #[weak]
        window,
        #[strong]
        fill,
        move |button| choose_ringtone(&window, button.root().and_downcast::<gtk::Window>(), fill.clone())
    ));
    remove.connect_clicked(glib::clone!(
        #[weak]
        window,
        #[strong]
        fill,
        move |_| {
            if let Err(error) = vox_core::ringtones::remove_imported(&window.store.data_folder()) {
                log::warn!("the imported ringtone: {error}");
            }
            let mut settings = window.store.settings();
            if Ringtone::parse(&settings.ringtone) == Ringtone::Imported {
                settings.ringtone = String::new();
                let _ = window.store.save_settings(&settings);
            }
            log::info!("the imported ringtone: removed");
            fill();
        }
    ));
}

/// Choose a Sound…: a sound file from GNOME's file chooser, checked (GStreamer plays sound from it, for at most 30
/// seconds), copied into the app's data folder in place of the one before, and chosen as the ringtone. A file refused
/// says why in a dialog.
fn choose_ringtone(window: &Rc<Window>, parent: Option<gtk::Window>, done: Rc<dyn Fn()>) {
    let filter = gtk::FileFilter::new();
    // Translators: the file chooser's filter for sound files, choosing a ringtone.
    filter.set_name(Some(tr("Sound Files")));
    filter.add_mime_type("audio/*");
    let filters = gtk::gio::ListStore::new::<gtk::FileFilter>();
    filters.append(&filter);
    // Translators: the file chooser's title, choosing a sound file as the ringtone.
    let dialog = gtk::FileDialog::builder().title(tr("Choose a Sound")).filters(&filters).default_filter(&filter).modal(true).build();
    let parent_for_alert = parent.clone();
    dialog.open(parent.as_ref(), None::<&gtk::gio::Cancellable>, glib::clone!(
        #[weak]
        window,
        move |result| {
            let Ok(file) = result else { return };
            let Some(path) = file.path() else { return toast(&window, tr("Choose a sound file on this computer")) };
            let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            let data = window.store.data_folder();
            crate::tasks::run(
                async move {
                    tokio::task::spawn_blocking(move || {
                        let duration = vox_linux::playback::Playback::sound_duration_of(&path);
                        vox_core::ringtones::check_import(duration).map_err(|refusal| refusal.message(&name))?;
                        // Translators: shown when a sound file chosen as the ringtone could not be copied; {name} is
                        // the file's name, {error} the system's words.
                        vox_core::ringtones::keep_imported(&data, &path).map_err(|error| fill(tr("“{name}” could not be copied: {error}"), &[("name", &name), ("error", &error)]))?;
                        log::info!("the imported ringtone: {name}, {:.1} s", duration.unwrap_or_default().as_secs_f64());
                        Ok::<(), String>(())
                    })
                    .await
                    .unwrap_or_else(|error| Err(error.to_string()))
                },
                move |kept| match kept {
                    Ok(()) => {
                        let mut settings = window.store.settings();
                        settings.ringtone = vox_core::ringtones::Ringtone::Imported.key();
                        let _ = window.store.save_settings(&settings);
                        done();
                    }
                    Err(message) => {
                        log::warn!("the imported ringtone: refused: {message}");
                        // Translators: the heading of the dialog saying why a sound file cannot be the ringtone.
                        let alert = adw::AlertDialog::new(Some(tr("Cannot Use This Sound")), Some(&message));
                        alert.add_response("close", tr("Close"));
                        alert.present(parent_for_alert.as_ref());
                    }
                },
            );
        }
    ));
}

/// Calls: echo cancellation, noise suppression, push to talk and the global mute key, the microphone, speakers and
/// camera (the same choice as the call window's menus and the sheet before joining), and where the strip of people
/// goes.
fn calls_page(window: &Rc<Window>) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    let settings = window.store.settings();
    // Translators: under the first group of Preferences' Calls page: Echo Cancellation and Noise Suppression are read
    // as a call starts.
    let microphone = adw::PreferencesGroup::builder().description(tr("Echo cancellation and noise suppression change from the next call")).build();
    // AEC3, on by default; an escape hatch for a speakerphone that cancels its own echo, a studio, or a room where it
    // misbehaves (ARCHITECTURE.md, "Audio").
    microphone.add(&setting_switch(window, SettingId::EchoCancellation, to_translate("Removes your speakers' sound from the microphone"), settings.echo_cancellation, |settings, on| settings.echo_cancellation = on));
    let suppressing = settings.noise_suppression_on();
    let noise = searchable(adw::SwitchRow::builder().subtitle(tr("Cleans the microphone before it is sent")).active(suppressing).build(), SettingId::NoiseSuppression);
    // RNNoise's switch, kept as `rnnoise` or `off` for the setting's older values.
    noise.connect_active_notify(glib::clone!(
        #[weak]
        window,
        move |row| {
            let mut settings = window.store.settings();
            settings.noise_suppression = if row.is_active() { "rnnoise" } else { "off" }.into();
            let _ = window.store.save_settings(&settings);
        }
    ));
    microphone.add(&noise);
    // Push to talk: Space, as in Talk's web client. Off, Space presses the focused button, as anywhere in GNOME.
    microphone.add(&setting_switch(window, SettingId::PushToTalk, to_translate("Hold Space in the call's window to talk while muted"), settings.push_to_talk, |settings, on| settings.push_to_talk = on));
    // The global mute key's question, asked now: the desktop's own dialog where no key is chosen, also after a cancel
    // that calls keep (`Window::choose_mute_key`).
    // Translators: under Global Mute Key in Preferences, Calls.
    let mute_key = searchable(adw::ActionRow::builder().subtitle(tr("Mutes and unmutes a call from any app. The desktop asks which key.")).build(), SettingId::GlobalMuteKey);
    // Translators: the button beside Global Mute Key in Preferences, Calls: opens the desktop's dialog for the key.
    let choose = gtk::Button::builder().label(tr("Choose…")).valign(gtk::Align::Center).build();
    choose.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| window.choose_mute_key()
    ));
    mute_key.add_suffix(&choose);
    mute_key.set_activatable_widget(Some(&choose));
    microphone.add(&mute_key);
    page.add(&microphone);

    let devices = adw::PreferencesGroup::builder().title(tr("Devices")).build();
    use vox_linux::media::DeviceKind;
    for (id, kind) in [(SettingId::Microphone, DeviceKind::Microphone), (SettingId::Speakers, DeviceKind::Speakers), (SettingId::Camera, DeviceKind::Camera)] {
        let names: Vec<String> = std::iter::once(tr("System Default").to_string()).chain(vox_linux::media::devices(kind).into_iter().map(|device| device.name)).collect();
        let labels: Vec<&str> = names.iter().map(String::as_str).collect();
        let current = match kind {
            DeviceKind::Microphone => settings.microphone.clone(),
            DeviceKind::Speakers => settings.speakers.clone(),
            DeviceKind::Camera => settings.camera.clone(),
        };
        let row = searchable(adw::ComboRow::builder().model(&gtk::StringList::new(&labels)).build(), id);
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
    let strip = searchable(
        adw::ComboRow::builder()
            .subtitle(tr("Beside or under a shared screen, on a wide window or a narrow one"))
            .model(&gtk::StringList::new(&[tr("Automatic"), tr("At the Side"), tr("Below")]))
            .build(),
        SettingId::PeopleStrip,
    );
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

/// Appearance: the conversation list, the app icon (not in a Flatpak, which offers no choice) and the top bar icon.
fn appearance_page(window: &Rc<Window>) -> Option<adw::PreferencesPage> {
    let groups: Vec<adw::PreferencesGroup> = [Some(conversations_group(window)), app_icon_group(window), top_bar_icon_group(window)].into_iter().flatten().collect();
    let page = adw::PreferencesPage::new();
    for group in &groups {
        page.add(group);
    }
    Some(page)
}

/// The conversation list: Show Favorites as a Grid, on by default (DESIGN.md, "The main window"), redrawn at once;
/// once flipped here, the choice holds over the default.
fn conversations_group(window: &Rc<Window>) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder().title(tr("Conversations")).build();
    let grid = setting_switch(
        window,
        SettingId::FavoritesGrid,
        // Translators: the line under Show Favorites as a Grid in Preferences.
        to_translate("Favorite conversations as pictures at the top of the list"),
        window.store.settings().favorites_grid,
        |settings, on| {
            settings.favorites_grid = on;
            settings.favorites_grid_chosen = true;
        },
    );
    grid.connect_active_notify(glib::clone!(
        #[weak]
        window,
        move |_| window.render_list()
    ));
    group.add(&grid);
    group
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
    let group = adw::PreferencesGroup::builder().description(description).build();
    searchable_group(&group, SettingId::AppIcon);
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
                            log::warn!("the app icon could not be kept: {error}");
                            // Translators: a toast when the chosen app icon could not be written on this computer.
                            toast(&window, tr("Cannot keep the app icon on this computer."));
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
/// read status, or typing, is also seeing the others'), where the server has them; and forgetting what Go To learned
/// on this computer.
fn privacy_page(window: &Rc<Window>) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    if let Some(group) = talk_privacy(window) {
        page.add(&group);
    }
    page.add(&forget_group(window));
    page
}

/// Forget What Go To Has Learned: asks, then empties what Go To learned on this computer (docs/palette.md, "The
/// Forget button"); its empty list shows the first run's order again.
fn forget_group(window: &Rc<Window>) -> adw::PreferencesGroup {
    // Translators: the button on the row Forget What Go To Has Learned, in Preferences, Privacy.
    let button = gtk::Button::builder().label(tr("Forget…")).valign(gtk::Align::Center).css_classes(["destructive-action"]).build();
    let row = searchable(adw::ActionRow::builder().subtitle(tr("The order Go To learned from what you picked. Kept only on this device.")).build(), SettingId::ForgetGoTo);
    row.add_suffix(&button);
    row.set_activatable_widget(Some(&button));
    button.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |button| {
            // Translators: asked before Go To forgets what it learned (Preferences, Privacy).
            let dialog = adw::AlertDialog::new(Some(tr("Forget What Go To Has Learned?")), Some(tr("Go To shows the conversations as on its first run again. Nothing else is removed.")));
            dialog.add_responses(&[("cancel", tr("Cancel")), ("forget", tr("Forget"))]);
            dialog.set_response_appearance("forget", adw::ResponseAppearance::Destructive);
            dialog.set_default_response(Some("cancel"));
            dialog.set_close_response("cancel");
            dialog.connect_response(Some("forget"), glib::clone!(
                #[weak]
                window,
                move |_, _| {
                    window.palette.forget_all();
                    // Translators: a toast in Preferences once Go To has forgotten what it learned.
                    toast(&window, tr("Go To has forgotten what it learned"));
                }
            ));
            dialog.present(Some(button));
        }
    ));
    let group = adw::PreferencesGroup::new();
    group.add(&row);
    group
}

/// Talk's settings for all as Preferences shows them (`vox_core::unified`): the app's values (the ones last set here,
/// else the first account's), and each signed-in account by its label (else its name) with its own.
fn talk_for_all(window: &Rc<Window>) -> (vox_core::unified::TalkValues, Vec<(String, vox_core::unified::TalkValues)>) {
    let values = window.app.talk_values();
    let app = vox_core::unified::app_values(&window.store.settings().talk, values.first().map(|(_, values)| values));
    let labelled = values
        .into_iter()
        .map(|(key, values)| {
            let label = window.label_of(&key).text;
            let name = if label.is_empty() { window.entry(&key).and_then(|entry| entry.driver.session()).map(|session| session.account.display_name).unwrap_or_default() } else { label };
            (name, values)
        })
        .collect();
    (app, labelled)
}

/// A row's line, with the accounts whose value differs after it ("Differs on Work") where there are any.
fn with_differs(line: &str, labels: &[String]) -> String {
    match vox_core::unified::differs_line(labels) {
        Some(differs) => format!("{line}\n{differs}"),
        None => line.to_owned(),
    }
}

/// The accounts' own Talk settings, one value for all (`vox_core::unified`); none where no account's server has
/// either, or none is signed in.
fn talk_privacy(window: &Rc<Window>) -> Option<adw::PreferencesGroup> {
    use vox_core::talk_api::settings::TalkSetting;
    window.session()?;
    let (values, labelled) = talk_for_all(window);
    let differs = vox_core::unified::differs(&values, &labelled);
    let group = adw::PreferencesGroup::builder().description(tr("Your account's settings in Talk, the same on every device.")).build();
    let mut any = false;
    for (id, subtitle, shared, offered, differ, setting) in [
        (
            SettingId::ShareReadStatus,
            tr("And see when others have read your messages"),
            values.share_read_status,
            labelled.iter().any(|(_, each)| each.share_read_status.is_some()),
            &differs.share_read_status,
            TalkSetting::ReadPrivacyPrivate as fn(bool) -> TalkSetting,
        ),
        (SettingId::ShareTyping, tr("And see when others are typing"), values.share_typing, labelled.iter().any(|(_, each)| each.share_typing.is_some()), &differs.share_typing, TalkSetting::TypingPrivacyPrivate),
    ] {
        // Shown where any account's server has it, as the catalog's feature says (and `shows`).
        let Some(shared) = shared.filter(|_| offered) else { continue };
        any = true;
        let row = searchable(adw::SwitchRow::builder().subtitle(with_differs(subtitle, differ)).active(shared).build(), id);
        row.connect_active_notify(glib::clone!(
            #[weak]
            window,
            move |row| {
                if window.session().is_none() {
                    return;
                }
                let (app, shared) = (window.driver().app(), row.is_active());
                // The app's value from now on, which an added account takes.
                let mut settings = window.store.settings();
                settings.talk.remember(&setting(!shared));
                let _ = window.store.save_settings(&settings);
                crate::tasks::run(async move { app.set_talk_setting(person(), setting(!shared), None).await }, glib::clone!(
                    #[weak]
                    window,
                    #[weak]
                    row,
                    move |outcome| {
                        // The capabilities carry the setting: fetched again, so the app follows it.
                        window.refresh_capabilities();
                        // The accounts it failed for are named, with more than one.
                        if let Some(words) = outcome.say(vox_core::failure::Action::ChangePreference, &window.labels()) {
                            toast(&window, &words);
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

/// A setting the person changed here, as the store's intents say who asked.
fn person() -> vox_core::store::Origin {
    vox_core::store::Origin::Person(vox_core::store::Gesture::Menu)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use vox_core::settings_rows::{rows_on, Platform};

    /// Every row Preferences names is in the catalog, and every Linux setting in the catalog names a row: the ids
    /// written in the files that build the rows (`searchable`) are the catalog's Linux ids, no more and no fewer. The
    /// compiler holds each id written to be one the catalog has.
    #[test]
    fn every_row_is_in_the_catalog_and_back() {
        let sources = [include_str!("preferences.rs"), include_str!("tray.rs"), include_str!("certificates.rs"), include_str!("agents_page.rs")];
        let mut named = BTreeSet::new();
        for source in sources {
            let code = source.split("\n#[cfg(test)]").next().unwrap_or_default();
            for (at, _) in code.match_indices("SettingId::") {
                let name: String = code[at + "SettingId::".len()..].chars().take_while(char::is_ascii_alphanumeric).collect();
                // Variants are written in camel case; `SettingId::ALL` and methods are not rows.
                if name.starts_with(|first: char| first.is_ascii_uppercase()) && name.chars().any(|letter| letter.is_ascii_lowercase()) {
                    named.insert(name);
                }
            }
        }
        let catalog: BTreeSet<String> = rows_on(Platform::Linux).map(|row| format!("{:?}", row.id)).collect();
        assert_eq!(named, catalog, "the rows named in Preferences and the catalog's Linux settings differ");
    }
}
