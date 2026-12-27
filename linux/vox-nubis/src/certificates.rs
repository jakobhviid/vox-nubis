//! Server certificates the system does not trust (DESIGN.md, "Sign-in and preferences"; SECURITY.md, "Certificates"): the
//! dialog that shows one and asks, the certificate of a signed-in server that changed, the certificate of the push
//! server or the High Performance Backend where they run on another host, and the trusted ones in Preferences.

use crate::window::{Session, Window};
use adw::prelude::*;
use gtk::glib;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use vox_core::talk_api::{Client, PresentedCertificate};
use vox_core::i18n::{fill, tr};

thread_local! {
    /// The certificates being asked about, by host and fingerprint: each is asked about once at a time.
    static ASKING: RefCell<HashSet<(String, String)>> = RefCell::new(HashSet::new());
    /// The changed certificates the person did not trust in this run, so a refresh does not ask again and again.
    static DECLINED: RefCell<HashSet<(String, String)>> = RefCell::new(HashSet::new());
}

/// Shows a certificate and asks whether to trust it: `on_trust` runs if the person trusts it, `on_cancel` if not.
/// While the same certificate is already being asked about, nothing is shown and neither runs.
pub fn ask(window: &Rc<Window>, certificate: &PresentedCertificate, on_trust: impl FnOnce(&Rc<Window>) + 'static, on_cancel: impl FnOnce(&Rc<Window>) + 'static) {
    ask_about(window, certificate, None, None, on_trust, on_cancel);
}

/// [`ask`], saying what the host is for where it is not the server itself (`used_for`: "Updates (Client Push)"), over
/// `over` where the question comes from another window than the main one (a call's).
fn ask_about(
    window: &Rc<Window>,
    certificate: &PresentedCertificate,
    used_for: Option<&str>,
    over: Option<&gtk::Widget>,
    on_trust: impl FnOnce(&Rc<Window>) + 'static,
    on_cancel: impl FnOnce(&Rc<Window>) + 'static,
) {
    let key = (certificate.host.clone(), certificate.sha256.clone());
    if !ASKING.with(|asking| asking.borrow_mut().insert(key.clone())) {
        return;
    }
    let dialog = dialog(certificate, used_for);
    let window_reference = Rc::downgrade(window);
    let handlers = RefCell::new(Some((on_trust, on_cancel)));
    dialog.connect_response(None, move |_, response| {
        ASKING.with(|asking| asking.borrow_mut().remove(&key));
        let (Some(window), Some((on_trust, on_cancel))) = (window_reference.upgrade(), handlers.borrow_mut().take()) else { return };
        if response == "trust" {
            on_trust(&window);
        } else {
            on_cancel(&window);
        }
    });
    dialog.present(Some(over.unwrap_or(window.window.upcast_ref())));
}

/// The dialog: what the server presented, and two answers. Trusting is not the suggested answer, nor a destructive
/// one: it is safe exactly when the fingerprint matches the one the server's administrator gave.
fn dialog(certificate: &PresentedCertificate, used_for: Option<&str>) -> adw::AlertDialog {
    let host = &certificate.host;
    let (heading, first) = match &certificate.trusted_before {
        // Translators: the dialog when a server's TLS certificate differs from the one trusted before. {host} is the
        // server's name (cloud.example.org).
        Some(_) => (tr("Certificate Changed"), fill(tr("The certificate of {host} is not the one you trusted for it before."), &[("host", host)])),
        None => match certificate.problem {
            // Translators: the dialog when the system does not trust a server's TLS certificate. {host} is the
            // server's name, {problem} why ("it has expired").
            Some(problem) => (tr("Untrusted Certificate"), fill(tr("This system does not trust the certificate of {host}: {problem}."), &[("host", host), ("problem", &vox_core::failure::distrust(problem, host))])),
            None => (tr("Untrusted Certificate"), fill(tr("The certificate of {host} is not trusted."), &[("host", host)])),
        },
    };
    // Translators: the second paragraph of the dialog about a server's untrusted certificate.
    let body = format!(
        "{first}\n\n{}",
        tr("Trust it only if its fingerprint below matches the one your server's administrator gave you. If it does not, someone may be between you and the server.")
    );
    let dialog = adw::AlertDialog::new(Some(heading), Some(&body));

    let list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).build();
    let property = |title: &str, value: &str| {
        let row = adw::ActionRow::builder().title(title).subtitle(value).use_markup(false).subtitle_selectable(true).css_classes(["property"]).build();
        list.append(&row);
        row
    };
    // Translators: the rows of the dialog about a server's TLS certificate: the server, what it is used for, who the
    // certificate names (Subject) and who signed it (Issuer), its dates, the names it was made for, and its
    // fingerprint.
    property(tr("Server"), host);
    if let Some(used_for) = used_for {
        property(tr("Used For"), used_for);
    }
    property(tr("Subject"), &certificate.subject);
    property(tr("Issuer"), if certificate.is_self_signed() { tr("The certificate itself (self-signed)") } else { &certificate.issuer });
    // Translators: the dates a certificate is valid between. {start} and {end} are dates (5 March 2026).
    property(tr("Valid"), &fill(tr("From {start} until {end}"), &[("start", &date(certificate.not_before)), ("end", &date(certificate.not_after))]));
    if !certificate.is_for_host() {
        // Translators: the names a certificate was made for, where it names none.
        let names = if certificate.names.is_empty() { tr("no names").to_string() } else { certificate.names.join(", ") };
        // Translators: the names a certificate was made for, which do not include the server's: {names} are those
        // names, {host} the server's.
        property(tr("Made For"), &fill(tr("{names}, not {host}"), &[("names", &names), ("host", host)]));
    }
    if certificate.is_out_of_date(vox_core::now_seconds()) {
        property(tr("Warning"), tr("It is not valid today"));
    }
    property(tr("Fingerprint (SHA-256)"), &two_lines(&certificate.fingerprint())).add_css_class("monospace");
    dialog.set_extra_child(Some(&list));

    dialog.add_responses(&[("cancel", tr("Cancel")), ("trust", tr("Trust This Certificate"))]);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog
}

/// A grouped fingerprint (`AB:CD:...`, 32 pairs) in two lines of 16 pairs, to compare by eye.
fn two_lines(fingerprint: &str) -> String {
    let pairs: Vec<&str> = fingerprint.split(':').collect();
    pairs.chunks(16).map(|line| line.join(":")).collect::<Vec<_>>().join("\n")
}

fn date(seconds: i64) -> String {
    glib::DateTime::from_unix_local(seconds).ok().and_then(|date| date.format(tr("%e %B %Y")).ok()).map(|text| text.trim().to_string()).unwrap_or_else(|| tr("an unknown date").into())
}

/// A request of a signed-in account (`driver`'s) was refused for its server's certificate: it changed, or the system
/// stopped trusting it. Asks once; trusted, it applies to every connection of that account at once and is kept with
/// it, and its list is fetched again.
pub fn refused_while_signed_in(window: &Rc<Window>, driver: &vox_core::driver::AccountDriver, certificate: &PresentedCertificate) {
    let Some(session) = driver.session() else { return };
    let driver = driver.clone();
    refused(window, session, certificate, None, None, move |_| driver.refresh());
}

/// The push server or the High Performance Backend of the account `session` is, on another host than its server,
/// presented a certificate the system does not trust (`used_for` says which, in the dialog). Asked as the server's
/// is: once, and trusted, for that account and kept with it; `then` runs once it is trusted (connect again). The
/// dialog shows over `over` where the refusal came to another window (a call's), else over the main window.
pub fn refused_elsewhere(window: &Rc<Window>, session: Session, certificate: &PresentedCertificate, used_for: &str, over: Option<&gtk::Widget>, then: impl FnOnce(&Rc<Window>) + 'static) {
    refused(window, session, certificate, Some(used_for), over, then);
}

/// Asks about a certificate one of `session`'s connections refused, and trusts it for that account alone: each
/// account trusts its own (Preferences lists them by account).
fn refused(window: &Rc<Window>, session: Session, certificate: &PresentedCertificate, used_for: Option<&str>, over: Option<&gtk::Widget>, then: impl FnOnce(&Rc<Window>) + 'static) {
    let key = (certificate.host.clone(), certificate.sha256.clone());
    if DECLINED.with(|declined| declined.borrow().contains(&key)) {
        return;
    }
    let trusted = certificate.to_trusted();
    let declined = match used_for {
        // Translators: a toast after one did not trust a server's certificate. {host} is the server's name.
        None => fill(tr("Not connected: the certificate of {host} is not trusted"), &[("host", &certificate.host)]),
        // Translators: a toast after one did not trust the certificate of a server the account uses beside its own
        // (for updates or calls). {host} is its name.
        Some(_) => fill(tr("{host} is not used: its certificate is not trusted"), &[("host", &certificate.host)]),
    };
    ask_about(
        window,
        certificate,
        used_for,
        over,
        move |window| {
            session.client.trust().trust(trusted);
            keep(window, &vox_core::store::AccountKey::of(&session.account), &session.client);
            then(window);
        },
        move |window| {
            DECLINED.with(|declined| declined.borrow_mut().insert(key));
            window.toast(&declined);
        },
    );
}

/// Keeps the client's trusted certificates with its account, `key`.
fn keep(window: &Window, key: &vox_core::store::AccountKey, client: &Client) {
    let Some(mut account) = window.store.accounts().into_iter().find(|account| account.key() == key.as_str()) else { return };
    account.trusted_certificates = client.trust().certificates();
    if let Err(error) = window.store.save_account(&account) {
        log::warn!("the trusted certificates could not be kept: {error}");
        // Translators: a toast when the certificates the person trusted could not be written on this computer.
        window.toast(tr("The trusted certificates could not be kept on this computer."));
    }
}

/// Preferences' trusted certificates, each account's (a certificate is trusted for one account's servers), each with
/// its account's label beneath it where there are two or more, and Remove; `None` when there are none.
pub fn preferences_group(window: &Rc<Window>) -> Option<adw::PreferencesGroup> {
    let several = window.entries().len() > 1;
    let trusted: Vec<_> = window
        .drivers()
        .into_iter()
        .filter_map(|driver| Some((driver.account_key()?, driver.session()?)))
        .flat_map(|(key, session)| session.client.trust().certificates().into_iter().map(move |certificate| (key.clone(), session.clone(), certificate)))
        .collect();
    if trusted.is_empty() {
        return None;
    }
    let group = adw::PreferencesGroup::builder()
        .description(tr("Certificates this system does not trust, trusted after checking their fingerprint. Once one is removed, Vox Nubis asks again the next time it connects."))
        .build();
    crate::preferences::searchable_group(&group, vox_core::settings_rows::SettingId::TrustedCertificates);
    for (key, session, certificate) in trusted {
        let fingerprint = vox_core::talk_api::tls::grouped_fingerprint(&certificate.sha256);
        // Translators: under a trusted certificate in Preferences: the date it expires.
        let mut subtitle = format!("{}\n{}\n{}", certificate.subject, fill(tr("Until {date}"), &[("date", &date(certificate.not_after))]), two_lines(&fingerprint));
        if several {
            let label = window.label_of(&key).text;
            let name = if label.is_empty() { session.account.display_name.clone() } else { label };
            // Translators: under a trusted certificate in Preferences, with more than one account: whose it is.
            // {account} is the account's label or name.
            subtitle = format!("{}\n{subtitle}", fill(tr("For {account}"), &[("account", &name)]));
        }
        let row = adw::ActionRow::builder().title(&certificate.host).subtitle(&subtitle).use_markup(false).subtitle_selectable(true).build();
        let remove = gtk::Button::builder().icon_name("user-trash-symbolic").tooltip_text(tr("Remove")).valign(gtk::Align::Center).css_classes(["flat"]).build();
        let client = session.client.clone();
        let host = certificate.host.clone();
        remove.connect_clicked(glib::clone!(
            #[weak]
            window,
            #[weak]
            group,
            #[weak]
            row,
            move |_| {
                client.trust().forget(&host);
                keep(&window, &key, &client);
                group.remove(&row);
            }
        ));
        row.add_suffix(&remove);
        group.add(&row);
    }
    Some(group)
}
