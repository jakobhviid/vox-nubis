//! The call bar (DESIGN.md, "The main window"): while the open conversation has a call this client is not in, a
//! slim bar at the top of the conversation says so, with how many people are in it, and offers Join (and Join with
//! Video in its menu). It follows the header's call buttons, from the same state (`vox_core::calls::CallControls`):
//! shown exactly while they offer Join, hidden while joining or in the call.
//!
//! The count comes from the call's participants (`GET call/{token}`), fetched when the bar shows and again with the
//! list's refreshes while it shows, at most every [`COUNT_EVERY`] (`vox_core::calls::call_count`). It never counts the
//! account: where the account is in the call on another device, the bar says "You're in this call on another device"
//! and its button is Join Here (a second session; Talk has no way to move the other). It leaves out this client's own
//! session from a leave the server did not confirm, and where that session is all the call holds, the bar hides: Join
//! would be into a call of nobody else. The leave itself is told again at each refresh, and at once when the network
//! comes back (the list is fetched then), so the server's count follows soon after.
//!
//! Over the conversation whose call this client holds (`Buttons::OnHold`, the call manager's), the bar says so instead,
//! with Resume (`Window::resume_call`) in Join's place and nothing counted.

use crate::tasks;
use crate::window::Window;
use adw::prelude::*;
use gtk::{gio, glib};
use std::cell::Cell;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};
use vox_core::calls::Buttons;
use vox_core::talk_api::Client;
use vox_core::i18n::tr;

/// How often the count is fetched again at most, while the bar shows.
const COUNT_EVERY: Duration = Duration::from_secs(10);

pub struct CallBar {
    revealer: gtk::Revealer,
    icon: gtk::Image,
    label: gtk::Label,
    join: adw::SplitButton,
    /// Resume, in Join's place while this conversation's call is on hold.
    resume: gtk::Button,
    window: Weak<Window>,
    client: Client,
    token: String,
    /// When the count was last asked for; none while the bar is hidden, so it is asked at once when it shows.
    counted: Cell<Option<Instant>>,
    /// The last count, while the bar shows.
    people: Cell<Option<usize>>,
    /// The last count found the account in the call on another device.
    elsewhere: Cell<bool>,
    /// Counts asked for so far: only the latest answer is shown, so a count asked for before this client left the
    /// call, answered after the count asked for since, does not put it back among the people.
    asked: Cell<u64>,
    /// The last count found nobody but a session this client left behind: the bar stays hidden.
    only_left_behind: Cell<bool>,
}

impl CallBar {
    pub fn new(window: &Rc<Window>, client: Client, token: &str) -> Rc<Self> {
        let icon = gtk::Image::builder().icon_name("call-start-symbolic").css_classes(["accent"]).build();
        // Two lines in a narrow window rather than cut short ("You're in this call on another device, with 2 others").
        let label = gtk::Label::builder()
            .xalign(0.0)
            .hexpand(true)
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .lines(2)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .build();
        let menu = gio::Menu::new();
        // Translators: in the menu beside Join on the bar of a call one is not in.
    menu.append(Some(tr("Join with Video")), Some("call-bar.join-video"));
        let join = adw::SplitButton::builder().label(vox_core::calls::call_bar_join(false)).menu_model(&menu).dropdown_tooltip(tr("More Ways to Join")).action_name("call-bar.join").valign(gtk::Align::Center).css_classes(["suggested-action"]).build();
        let resume = gtk::Button::builder().label(vox_core::calls::resume_label()).valign(gtk::Align::Center).css_classes(["suggested-action"]).visible(false).build();
        let bar = gtk::Box::builder().spacing(10).css_classes(["call-bar"]).build();
        bar.append(&icon);
        bar.append(&label);
        bar.append(&join);
        bar.append(&resume);
        let revealer = gtk::Revealer::builder().child(&bar).transition_type(gtk::RevealerTransitionType::SlideDown).reveal_child(false).build();
        let this = Rc::new(CallBar {
            revealer,
            icon,
            label,
            join,
            resume,
            window: Rc::downgrade(window),
            client,
            token: token.to_string(),
            counted: Cell::new(None),
            people: Cell::new(None),
            elsewhere: Cell::new(false),
            asked: Cell::new(0),
            only_left_behind: Cell::new(false),
        });
        let actions = gio::SimpleActionGroup::new();
        for (name, video) in [("join", false), ("join-video", true)] {
            let action = gio::SimpleAction::new(name, None);
            action.connect_activate(glib::clone!(
                #[weak]
                this,
                move |_, _| {
                    if let Some(window) = this.window.upgrade() {
                        window.join_call(&this.token, video, vox_core::call_basics::Entry::Start);
                    }
                }
            ));
            actions.add_action(&action);
        }
        this.resume.connect_clicked(glib::clone!(
            #[weak]
            this,
            move |_| {
                if let Some(window) = this.window.upgrade() {
                    window.resume_call();
                }
            }
        ));
        this.revealer.insert_action_group("call-bar", Some(&actions));
        this.show_count();
        this
    }

    pub fn widget(&self) -> &gtk::Revealer {
        &self.revealer
    }

    /// Follows the header's call buttons: shown while they offer Join, counting, or while they say On Hold.
    pub fn update(self: &Rc<Self>, buttons: Buttons) {
        let held = buttons == Buttons::OnHold;
        self.join.set_visible(!held);
        self.resume.set_visible(held);
        self.icon.set_icon_name(Some(if held { "media-playback-pause-symbolic" } else { "call-start-symbolic" }));
        let shown = buttons == Buttons::Join;
        self.revealer.set_reveal_child(held || (shown && !self.only_left_behind.get()));
        if !shown {
            self.asked.set(self.asked.get() + 1);
            self.counted.set(None);
            self.people.set(None);
            self.elsewhere.set(false);
            self.only_left_behind.set(false);
            self.show_count();
            if held {
                self.label.set_label(vox_core::calls::on_hold_bar_text());
            }
            return;
        }
        if self.counted.get().is_some_and(|asked| asked.elapsed() < COUNT_EVERY) {
            return;
        }
        self.counted.set(Some(Instant::now()));
        let asked = self.asked.get() + 1;
        self.asked.set(asked);
        let (client, token) = (self.client.clone(), self.token.clone());
        tasks::run(async move { client.call_participants(&token).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                // Hidden meanwhile, or counted again since: this count is out of date.
                if this.asked.get() != asked {
                    return;
                }
                if let Ok(peers) = result {
                    let window = this.window.upgrade();
                    let left_behind = window.as_ref().map(|window| window.sessions_left_behind(&this.token)).unwrap_or_default();
                    let own = window.map(|window| window.own_of(&window.driver_for(&this.token))).unwrap_or_default();
                    let count = vox_core::calls::call_count(&peers, &left_behind, &own);
                    this.people.set(Some(count.people));
                    this.elsewhere.set(count.elsewhere);
                    this.only_left_behind.set(count.only_left_behind);
                    this.revealer.set_reveal_child(!this.only_left_behind.get());
                    this.show_count();
                }
            }
        ));
    }

    /// Counts again now, whatever the last count's age: after this client left the call, which the count taken as it
    /// hung up still included.
    pub fn recount(self: &Rc<Self>, buttons: Buttons) {
        self.counted.set(None);
        self.update(buttons);
    }

    fn show_count(&self) {
        self.label.set_label(&vox_core::calls::call_bar_text(self.people.get(), self.elsewhere.get()));
        self.join.set_label(&vox_core::calls::call_bar_join(self.elsewhere.get()));
    }
}
