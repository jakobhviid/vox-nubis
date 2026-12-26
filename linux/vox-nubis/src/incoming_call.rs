//! An incoming call while Vox Nubis has the focus (DESIGN.md, "The call window"): the window shows a dialog of its
//! own, in place of the desktop's notification, with the caller's picture and name, the conversation, and Answer,
//! Answer with Video and Decline (Join, Join with Video and Dismiss for a group's call). It lasts as long as the call
//! rings (`sounds`): it goes when the call is joined here, answered or declined elsewhere, ends, or rings out. Decline
//! stops that call's ringing, and only that call's. While someone types in a text field (Go To, the composer), the
//! dialog would take the focus and the next Return with it: the desktop's notification rings instead, which takes no
//! focus, and the dialog comes once the typing pauses, if the call still rings.

use crate::tasks;
use crate::window::Window;
use adw::prelude::*;
use gtk::glib;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use vox_core::talk_api::conversations::Conversation;
use vox_core::i18n::tr;

thread_local! {
    /// The dialog showing, and its call's conversation: one at a time.
    static SHOWN: RefCell<Option<(String, adw::Dialog)>> = const { RefCell::new(None) };
}

/// The app's window that has the focus (the main window or the call's), if any: where the dialog goes, and whether
/// the desktop would show the call's notification at all.
pub fn focused_window(window: &Window) -> Option<gtk::Window> {
    let app = window.window.application()?;
    app.windows().into_iter().find(|candidate| candidate.is_active())
}

/// The width below which the dialog's buttons stack, as the conversation's header narrows.
const NARROW: i32 = 450;

/// The dialog's buttons side by side (Dismiss, Join with Video, Join) or one above the other (Join on top).
fn stack_buttons(buttons: &gtk::Box, join: &gtk::Button, dismiss: &gtk::Button, vertical: bool) {
    let (first, last) = if vertical { (join, dismiss) } else { (dismiss, join) };
    buttons.set_orientation(if vertical { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal });
    buttons.reorder_child_after(first, None::<&gtk::Widget>);
    buttons.reorder_child_after(last, buttons.last_child().as_ref());
}

/// Shows the dialog for `conversation`'s call over `parent`, while it rings; whether it shows. Nothing when another
/// call's dialog shows already, or this call no longer rings as the window drew it from the store (`sounds::ring`),
/// whose stop closes the dialog.
pub fn show(window: &Rc<Window>, conversation: &Conversation, parent: &gtk::Window) -> bool {
    let token = conversation.token.clone();
    if SHOWN.with(|shown| shown.borrow().is_some()) || !crate::sounds::is_ringing(&token) {
        return false;
    }
    if crate::util::typing_now(parent) {
        show_when_typing_pauses(window, token);
        return false;
    }
    let announcement = vox_core::calls::announce(conversation);
    // During another call it rings as call waiting: End & Answer, Hold & Answer where the call is up, and Decline.
    let look = window.driver_for(&token).ring_look(vox_core::store::ConversationKey::token_of(&token));
    let (waiting, holdable) = look.waiting();
    // Translators: the title of the dialog that rings for a call.
    let title = if waiting { vox_core::calls::waiting_title() } else { tr("Incoming Call") };
    let dialog = adw::Dialog::builder().title(title).content_width(420).build();
    let name = announcement.caller.as_ref().map(|(_, name)| name.clone()).unwrap_or_else(|| conversation.display_name.clone());
    let avatar = adw::Avatar::new(96, Some(&name), true);
    match announcement.caller.as_ref().and_then(|(user, _)| user.clone()).filter(|_| announcement.conversation.is_some()) {
        // In a group, the caller's own picture; in a one-to-one the conversation's is theirs.
        Some(user) => load_user_avatar(window, &token, &user, &avatar),
        None => window.load_conversation_avatar(conversation, &avatar),
    }
    let heading = gtk::Label::builder().label(&announcement.heading).css_classes(["title-2"]).wrap(true).justify(gtk::Justification::Center).build();
    let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).margin_start(24).margin_end(24).margin_bottom(24).build();
    column.append(&avatar);
    column.append(&heading);
    if let Some(name) = &announcement.conversation {
        column.append(&gtk::Label::builder().label(name).css_classes(["dim-label"]).wrap(true).justify(gtk::Justification::Center).build());
    }
    // Dismiss first, and focused: someone typing when the call comes in must not join it with Enter.
    let (join_label, video_label, dismiss_label) = announcement.buttons();
    use vox_core::store::calls::WaitingOffer;
    // Waiting: End & Answer in Answer with Video's place, Hold & Answer in Answer's (where the call is up).
    let (join_label, video_label) = match (waiting, holdable) {
        (false, _) => (join_label, video_label),
        (true, true) => (announcement.waiting_button(WaitingOffer::AnswerHolding), announcement.waiting_button(WaitingOffer::AnswerEnding)),
        (true, false) => (announcement.waiting_button(WaitingOffer::AnswerEnding), ""),
    };
    let dismiss = gtk::Button::builder().label(dismiss_label).css_classes(["pill"]).build();
    let video = gtk::Button::builder().label(video_label).css_classes(["pill"]).visible(!video_label.is_empty()).build();
    let join = gtk::Button::builder().label(join_label).css_classes(["pill", "suggested-action"]).build();
    let buttons = gtk::Box::builder().spacing(12).homogeneous(true).margin_top(12).build();
    buttons.append(&dismiss);
    buttons.append(&video);
    buttons.append(&join);
    column.append(&buttons);
    // On a phone's width the three do not fit side by side: one above the other, Join on top, as a narrow
    // AdwAlertDialog stacks its responses. Set from the window's width before the dialog is first measured (a
    // bottom sheet keeps the height it opened with), and by the breakpoint as the window changes.
    stack_buttons(&buttons, &join, &dismiss, parent.width() > 0 && parent.width() <= NARROW);
    let narrow = adw::Breakpoint::new(adw::BreakpointCondition::parse(&format!("max-width: {NARROW}sp")).expect("a valid condition"));
    for vertical in [true, false] {
        let stack = glib::clone!(
            #[weak]
            buttons,
            #[weak]
            join,
            #[weak]
            dismiss,
            move |_: &adw::Breakpoint| stack_buttons(&buttons, &join, &dismiss, vertical)
        );
        if vertical {
            narrow.connect_apply(stack);
        } else {
            narrow.connect_unapply(stack);
        }
    }
    dialog.add_breakpoint(narrow);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::builder().show_title(false).build());
    // A bottom sheet on a short window scrolls rather than cutting off the buttons.
    let scrolled = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).child(&column).build();
    view.set_content(Some(&scrolled));
    dialog.set_child(Some(&view));
    dialog.set_focus(Some(&dismiss));

    // Joining closes it as a join; any other close (Dismiss, Escape, its close button) dismisses the call. Its ring
    // stopping elsewhere closes it too, which dismisses nothing more.
    let joining = Rc::new(Cell::new(false));
    for (button, second) in [(&join, false), (&video, true)] {
        button.connect_clicked(glib::clone!(
            #[weak]
            window,
            #[weak]
            dialog,
            #[strong]
            joining,
            #[strong]
            token,
            move |_| {
                joining.set(true);
                dialog.close();
                match (waiting, holdable, second) {
                    // Hold & Answer.
                    (true, true, false) => window.hold_and_answer(&token, false),
                    // End & Answer: starting it hangs up the call this client is in.
                    (true, _, _) => window.join_call(&token, false, vox_core::call_basics::Entry::Answer),
                    (false, _, with_video) => window.join_call(&token, with_video, vox_core::call_basics::Entry::Answer),
                }
            }
        ));
    }
    dismiss.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    dialog.connect_closed(glib::clone!(
        #[weak]
        window,
        #[strong]
        token,
        move |_| {
            SHOWN.with(|shown| shown.borrow_mut().take());
            if !joining.get() {
                window.dismiss_call(&token);
            }
        }
    ));
    crate::sounds::when_stopped(
        &token,
        glib::clone!(
            #[weak]
            dialog,
            move || {
                dialog.force_close();
            }
        ),
    );
    // One is enough: with the dialog showing, the desktop's notification of the same call goes (GNOME shows an
    // urgent one's banner even over the focused app). A missed call is still told by a notification of its own.
    if let Some(app) = window.window.application() {
        crate::ring_notification::withdraw(&app, &token);
    }
    SHOWN.with(|shown| *shown.borrow_mut() = Some((token, dialog.clone())));
    dialog.present(Some(parent));
    true
}

/// How often a call waiting for the typing to pause looks again.
const TYPING_CHECK: std::time::Duration = std::time::Duration::from_secs(1);

/// The dialog for the call in `token`, once nobody types in the window in front: looked at every second while the
/// call rings. Another window coming to the front shows it there (`show_ringing`).
fn show_when_typing_pauses(window: &Rc<Window>, token: String) {
    glib::timeout_add_local(TYPING_CHECK, glib::clone!(
        #[weak]
        window,
        #[upgrade_or]
        glib::ControlFlow::Break,
        move || {
            if SHOWN.with(|shown| shown.borrow().is_some()) || !crate::sounds::is_ringing(&token) || window.in_call(&token) {
                return glib::ControlFlow::Break;
            }
            let Some(parent) = focused_window(&window) else { return glib::ControlFlow::Break };
            if crate::util::typing_now(&parent) {
                return glib::ControlFlow::Continue;
            }
            if let Some(conversation) = window.conversations().into_iter().find(|conversation| conversation.token == token) {
                show(&window, &conversation, &parent);
            }
            glib::ControlFlow::Break
        }
    ));
}

/// Shows the dialog for a call still ringing, when the window comes to the front while it rings (its notification's
/// banner shown before, and gone).
pub fn show_ringing(window: &Rc<Window>) {
    let Some(parent) = focused_window(window) else { return };
    let ringing = crate::sounds::ringing();
    let conversation = window.conversations().into_iter().find(|conversation| ringing.contains(&conversation.token) && !window.in_call(&conversation.token));
    if let Some(conversation) = conversation {
        show(window, &conversation, &parent);
    }
}

fn load_user_avatar(window: &Rc<Window>, token: &str, user: &str, avatar: &adw::Avatar) {
    let Some(session) = window.driver_for(token).session() else { return };
    let (client, user) = (session.client.clone(), user.to_string());
    let dark = adw::StyleManager::default().is_dark();
    tasks::run(async move { client.user_avatar(&user, 192, dark).await.ok() }, glib::clone!(
        #[weak]
        avatar,
        move |bytes: Option<Vec<u8>>| {
            if let Some(texture) = bytes.and_then(|bytes| crate::util::texture(&bytes)) {
                avatar.set_custom_image(Some(&texture));
            }
        }
    ));
}
