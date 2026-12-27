//! People's statuses as both apps show them (DESIGN.md, "Presence and unread"): each status's words, whether it has a
//! dot on a picture, the dot's colour role, its palette and its mark, the line beneath one's own name at the sidebar's
//! foot, and what that line says while one's status is not known yet. One copy, so the apps say and colour the same.
//!
//! **Rules.**
//! - A dot on a picture means presence, and only presence: its colour is the information. Unread messages are never a
//!   dot (they are a count, `conversations::Capsule`).
//! - Five statuses may be set (online, away, busy, do not disturb, invisible), in that order ([`SETTABLE`]); the
//!   server may also answer offline, or a status this version does not know ("Another status").
//! - Someone else's picture has a dot for online, away, busy and do not disturb; none for offline, invisible (which
//!   others see as offline) or a status not known. One's own has a grey dot for invisible too, as only one sees it.
//! - The colours ([`Colour::fill`]): online green, away yellow, busy red (Talk sets busy while one is in a call), do
//!   not disturb red with a white bar. Busy and do not disturb are told apart by the bar, not by a second red.
//! - Each dot is ringed in the colour of what is behind it, and reads at 3:1 or more against the apps' light and
//!   dark backgrounds (WCAG's non-text contrast), its mark at 3:1 or more on the dot.
//! - A dot large enough ([`MARKS_FROM`], the Mac's favourites) carries a mark for those who do not tell the colours
//!   apart ([`Mark`]): a check, a clock, a handset, the bar. A smaller dot has only do not disturb's bar.
//! - One's own status is never claimed before the server said it: "Connecting…" before the first connection, "No
//!   status yet" once connected until it answers (or where the account never set one).
//! - A server whose user_status app is off has no statuses (no capability `user_status`): the line says so, and the
//!   apps offer no status to set there.

use crate::i18n::{fill, to_translate, tr};
pub use talk_api::user_status::StatusType;

/// The statuses one may set, in the menus' order: the key the apps use for each (Talk's own word) and its words.
// Translators: the statuses one may set, in the account menu and the top bar icon's menu. Invisible: others see one
// as offline.
pub const SETTABLE: [(StatusType, &str, &str); 5] = [(StatusType::Online, "online", to_translate("Online")), (StatusType::Away, "away", to_translate("Away")), (StatusType::Busy, "busy", to_translate("Busy")), (StatusType::Dnd, "dnd", to_translate("Do Not Disturb")), (StatusType::Invisible, "invisible", to_translate("Invisible"))];

/// A status dot's colour role. Each app draws it in the palette below ([`Colour::fill`], [`Colour::glyph`]): Linux
/// through the style rules [`css`] writes, the Mac through the bridge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Colour {
    Online,
    Away,
    /// Busy, which Talk also sets while one is in a call: red, with a handset where the dot has a mark.
    Busy,
    /// Red, with a white bar.
    DoNotDisturb,
    /// One's own invisible status: grey.
    Invisible,
}

/// The mark inside a dot, for those who do not tell its colours apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mark {
    /// Online.
    Check,
    /// Away: a clock rather than a moon, which on the Mac means a Focus (do not disturb).
    Clock,
    /// Busy, and in a call.
    Handset,
    /// Do not disturb: a bar across the dot, at every size.
    Bar,
}

/// The smallest dot, in points (pixels on Linux), that carries every [`Mark`]: the Mac's favourites have them; the
/// rows' and lists' smaller dots have only do not disturb's bar.
pub const MARKS_FROM: f64 = 14.0;

impl Colour {
    /// The role's name, as a style class (`status-dot` and this).
    pub fn key(self) -> &'static str {
        match self {
            Colour::Online => "online",
            Colour::Away => "away",
            Colour::Busy => "busy",
            Colour::DoNotDisturb => "dnd",
            Colour::Invisible => "invisible",
        }
    }

    /// Every role, for an app removing the one shown before showing another.
    pub const ALL: [Colour; 5] = [Colour::Online, Colour::Away, Colour::Busy, Colour::DoNotDisturb, Colour::Invisible];

    /// The dot's colour as six hex digits (`1f9254`), in the light or the dark style: each reads at 3:1 or more on
    /// the apps' backgrounds in that style. GNOME's palette where it reads (red, the greys), darker green and yellow
    /// in the light style and a lighter red in the dark one where it does not.
    pub fn fill(self, dark: bool) -> &'static str {
        match (self, dark) {
            (Colour::Online, false) => "1f9254",
            (Colour::Online, true) => "33d17a",
            (Colour::Away, false) => "a86f00",
            (Colour::Away, true) => "f6d32d",
            (Colour::Busy | Colour::DoNotDisturb, false) => "e01b24",
            (Colour::Busy | Colour::DoNotDisturb, true) => "f66151",
            (Colour::Invisible, false) => "77767b",
            (Colour::Invisible, true) => "9a9996",
        }
    }

    /// The mark's colour on the dot, as six hex digits: white, or near black on the dark style's light green and
    /// yellow, where white would not read. Red keeps its white bar in both.
    pub fn glyph(self, dark: bool) -> &'static str {
        match (self, dark) {
            (Colour::Online | Colour::Away, true) => "1e1e1e",
            _ => "ffffff",
        }
    }

    /// The mark a dot of `size` points carries: every mark from [`MARKS_FROM`], else only do not disturb's bar.
    pub fn mark(self, size: f64) -> Option<Mark> {
        let mark = match self {
            Colour::Online => Mark::Check,
            Colour::Away => Mark::Clock,
            Colour::Busy => Mark::Handset,
            Colour::DoNotDisturb => Mark::Bar,
            Colour::Invisible => return None,
        };
        (size >= MARKS_FROM || mark == Mark::Bar).then_some(mark)
    }

    /// The status the dot shows, in words, for a screen reader: "Online", "Away", "Busy", "Do Not Disturb",
    /// "Invisible".
    pub fn words(self) -> &'static str {
        words(match self {
            Colour::Online => StatusType::Online,
            Colour::Away => StatusType::Away,
            Colour::Busy => StatusType::Busy,
            Colour::DoNotDisturb => StatusType::Dnd,
            Colour::Invisible => StatusType::Invisible,
        })
    }
}

/// The dots' colours as GTK style rules, from the palette above, for Linux's `style.css` to add to: `.status-dot.online`
/// and the others, and the same under `.dark` (the window's class in the dark style).
pub fn css() -> String {
    let mut css = String::new();
    for colour in Colour::ALL {
        for (scope, dark) in [("", false), (".dark ", true)] {
            css.push_str(&format!("{scope}.status-dot.{} {{ background-color: #{}; color: #{}; }}\n", colour.key(), colour.fill(dark), colour.glyph(dark)));
        }
    }
    css
}

/// A status from Talk's word for it (`online`, `away`, `busy`, `dnd`, `invisible`, `offline`); another word is
/// [`StatusType::Other`].
pub fn parse(word: &str) -> StatusType {
    match word {
        "online" => StatusType::Online,
        "away" => StatusType::Away,
        "busy" => StatusType::Busy,
        "dnd" => StatusType::Dnd,
        "invisible" => StatusType::Invisible,
        "offline" => StatusType::Offline,
        _ => StatusType::Other,
    }
}

/// A status's key among [`SETTABLE`]; none for offline and a status not known, which no menu item names.
pub fn key(status: StatusType) -> Option<&'static str> {
    SETTABLE.iter().find(|(known, _, _)| *known == status).map(|(_, key, _)| *key)
}

/// A status in words: "Online", "Away", "Busy", "Do Not Disturb", "Invisible", "Offline", or "Another status".
pub fn words(status: StatusType) -> &'static str {
    match SETTABLE.iter().find(|(known, _, _)| *known == status) {
        Some((_, _, words)) => tr(words),
        // Translators: a status: the person is not connected.
        None if status == StatusType::Offline => tr("Offline"),
        // Translators: a status Vox Nubis does not know (a newer server's).
        None => tr("Another status"),
    }
}

/// The dot on someone else's avatar, by Talk's word for their status: none for offline, invisible (others see it as
/// offline) and a status not known, nor where the server tells none.
pub fn dot(status: Option<&str>) -> Option<Colour> {
    match parse(status?) {
        StatusType::Online => Some(Colour::Online),
        StatusType::Away => Some(Colour::Away),
        StatusType::Busy => Some(Colour::Busy),
        StatusType::Dnd => Some(Colour::DoNotDisturb),
        StatusType::Invisible | StatusType::Offline | StatusType::Other => None,
    }
}

/// The dot on one's own avatar: as [`dot`], and grey for invisible, which only one sees.
pub fn own_dot(status: Option<StatusType>) -> Option<Colour> {
    match status? {
        StatusType::Invisible => Some(Colour::Invisible),
        StatusType::Online => Some(Colour::Online),
        StatusType::Away => Some(Colour::Away),
        StatusType::Busy => Some(Colour::Busy),
        StatusType::Dnd => Some(Colour::DoNotDisturb),
        StatusType::Offline | StatusType::Other => None,
    }
}

/// One's own status, as far as it is known.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Own {
    /// Not connected yet since the app started.
    Connecting,
    /// The server no longer takes the account's sign-in (or its credential is gone): it needs signing in again.
    SignInNeeded,
    /// Connected; the server has not told a status (not yet, or the account never set one).
    NotKnown,
    /// Connected to a server that has no statuses (its user_status app is off).
    NotOffered,
    /// The server's status, with its message while it has one.
    Known { status: StatusType, message: Option<String> },
}

impl Own {
    /// From what the app knows: whether it connected yet, whether the server has statuses at all, and its status
    /// and message.
    pub fn new(connected: bool, offered: bool, status: Option<StatusType>, message: Option<&str>) -> Self {
        match (connected, status) {
            (false, _) => Own::Connecting,
            (true, _) if !offered => Own::NotOffered,
            (true, None) => Own::NotKnown,
            (true, Some(status)) => Own::Known { status, message: message.map(str::trim).filter(|message| !message.is_empty()).map(str::to_string) },
        }
    }

    /// The line beneath one's name: "Away", "Away · In a meeting", "Connecting…", "No status yet" or "Needs signing in
    /// again".
    pub fn line(&self) -> String {
        match self {
            // Translators: beneath one's name at the sidebar's foot, before the app has connected.
            Own::Connecting => tr("Connecting…").to_string(),
            // Translators: beneath one's name at the sidebar's foot, and under the account's name in the Mac's Settings,
            // Accounts, when the server no longer takes its sign-in.
            Own::SignInNeeded => tr("Needs signing in again").to_string(),
            // Translators: beneath one's name at the sidebar's foot, while the server has told no status.
            Own::NotKnown => tr("No status yet").to_string(),
            // Translators: beneath one's name at the sidebar's foot, where the server has no statuses (its status
            // app is off).
            Own::NotOffered => tr("No statuses on this server").to_string(),
            Own::Known { status, message: None } => words(*status).to_string(),
            // Translators: beneath one's name at the sidebar's foot: {status} is the status ("Away"), {message} the
            // status message.
            Own::Known { status, message: Some(message) } => fill(tr("{status} · {message}"), &[("status", &words(*status)), ("message", message)]),
        }
    }

    /// The dot on one's avatar: none until the status is known.
    pub fn dot(&self) -> Option<Colour> {
        match self {
            Own::Known { status, .. } => own_dot(Some(*status)),
            _ => None,
        }
    }

    /// The status menus' radio item to mark: none until the status is known, or for offline and a status not known.
    pub fn key(&self) -> Option<&'static str> {
        match self {
            Own::Known { status, .. } => key(*status),
            _ => None,
        }
    }
}

/// One account's status, for the sidebar's foot with more than one account (SPEC.md, "More than one account").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    /// Its label ("Work"), or its user's name where its label is empty.
    pub label: String,
    /// Whether it takes the status for all: its server has statuses, and it keeps no status of its own.
    pub takes_part: bool,
    pub own: Own,
}

/// Which account the foot speaks for with more than one account: the first that takes the status for all, else the
/// first. Its status is the menu's mark and the dot; with one account, that account. An account that needs signing
/// in again takes no part.
pub fn shown(parts: &[Part]) -> usize {
    parts.iter().position(|part| part.takes_part && part.own != Own::SignInNeeded).unwrap_or(0)
}

/// The line beneath one's name with more than one account: the shown account's ("Online", "Away · In a meeting"),
/// then each other account whose status is another, by its label ("Online · Work: Away"), as a status set elsewhere
/// or an account's own lasting status leaves it, and each that needs signing in again ("Online · Work needs signing in
/// again"). With one account, its line.
pub fn line_for_all(parts: &[Part]) -> String {
    let shown_index = shown(parts);
    let Some(first) = parts.get(shown_index) else { return Own::Connecting.line() };
    let mut line = first.own.line();
    let shown_status = match &first.own {
        Own::Known { status, .. } => Some(*status),
        _ => None,
    };
    for (index, part) in parts.iter().enumerate() {
        if index == shown_index {
            continue;
        }
        if part.own == Own::SignInNeeded {
            // Translators: beneath one's name at the sidebar's foot, after the status, for another account the server
            // signed out: {label} is the account's label ("Work").
            let other = fill(tr("{label} needs signing in again"), &[("label", &part.label)]);
            // Translators: beneath one's name at the sidebar's foot: {status} is the status ("Away"), {message} the
            // status message.
            line = fill(tr("{status} · {message}"), &[("status", &line), ("message", &other)]);
            continue;
        }
        let Some(shown_status) = shown_status else { continue };
        if let Own::Known { status, .. } = &part.own {
            if *status != shown_status {
                // Translators: beneath one's name at the sidebar's foot, after the status, for another account whose
                // status differs: {label} is the account's label ("Work"), {status} its status ("Away").
                let other = fill(tr("{label}: {status}"), &[("label", &part.label), ("status", &words(*status))]);
                // Translators: beneath one's name at the sidebar's foot: {status} is the status ("Away"), {message} the
                // status message.
                line = fill(tr("{status} · {message}"), &[("status", &line), ("message", &other)]);
            }
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_foot_speaks_for_the_status_for_all_and_names_the_accounts_that_differ() {
        let part = |label: &str, takes_part: bool, own: Own| Part { label: label.into(), takes_part, own };
        let known = |status| Own::Known { status, message: None };
        // All alike: the status alone.
        let alike = [part("Home", true, known(StatusType::Online)), part("Work", true, known(StatusType::Online))];
        assert_eq!((shown(&alike), line_for_all(&alike).as_str()), (0, "Online"));
        // Set elsewhere on one, or an account's own lasting status: named by its label.
        let differ = [part("Home", true, Own::Known { status: StatusType::Online, message: Some("At my desk".into()) }), part("Work", false, known(StatusType::Away))];
        assert_eq!(line_for_all(&differ), "Online · At my desk · Work: Away");
        // The first keeps a status of its own: the foot speaks for the second, which takes the status for all.
        let first_own = [part("Home", false, known(StatusType::Dnd)), part("Work", true, known(StatusType::Busy))];
        assert_eq!((shown(&first_own), line_for_all(&first_own).as_str()), (1, "Busy · Home: Do Not Disturb"));
        // A server without statuses, or one not connected yet, says nothing of its own.
        let quiet = [part("Home", true, known(StatusType::Away)), part("Work", false, Own::NotOffered), part("Lab", true, Own::Connecting)];
        assert_eq!(line_for_all(&quiet), "Away");
        // One account: its own line.
        assert_eq!(line_for_all(&[part("", true, Own::NotKnown)]), "No status yet");
    }

    #[test]
    fn an_account_that_needs_signing_in_again_is_named_and_takes_no_part() {
        let part = |label: &str, takes_part: bool, own: Own| Part { label: label.into(), takes_part, own };
        let known = |status| Own::Known { status, message: None };
        // The first signed out by its server: the foot speaks for the next, and names the first.
        let first_out = [part("Home", true, Own::SignInNeeded), part("Work", true, known(StatusType::Online))];
        assert_eq!((shown(&first_out), line_for_all(&first_out).as_str()), (1, "Online · Home needs signing in again"));
        // Named whatever the shown account's state, after the accounts whose status differs.
        let still = [part("Home", true, Own::Connecting), part("Work", true, Own::SignInNeeded)];
        assert_eq!(line_for_all(&still), "Connecting… · Work needs signing in again");
        let differ = [part("Home", true, known(StatusType::Online)), part("Work", true, Own::SignInNeeded), part("Lab", false, known(StatusType::Away))];
        assert_eq!(line_for_all(&differ), "Online · Work needs signing in again · Lab: Away");
        // Every account out: the first's own line.
        let all_out = [part("Home", true, Own::SignInNeeded), part("Work", true, Own::SignInNeeded)];
        assert_eq!((shown(&all_out), line_for_all(&all_out).as_str()), (0, "Needs signing in again · Work needs signing in again"));
        assert_eq!((Own::SignInNeeded.dot(), Own::SignInNeeded.key()), (None, None));
    }

    #[test]
    fn every_status_has_words_and_unknown_ones_are_another_status() {
        assert_eq!(words(StatusType::Online), "Online");
        assert_eq!(words(StatusType::Away), "Away");
        assert_eq!(words(StatusType::Busy), "Busy");
        assert_eq!(words(StatusType::Dnd), "Do Not Disturb");
        assert_eq!(words(StatusType::Invisible), "Invisible");
        assert_eq!(words(StatusType::Offline), "Offline");
        assert_eq!(words(StatusType::Other), "Another status");
    }

    #[test]
    fn talk_words_parse_and_settable_ones_have_keys() {
        for (status, key_word, _) in SETTABLE {
            assert_eq!(parse(key_word), status);
            assert_eq!(key(status), Some(key_word));
        }
        assert_eq!(parse("offline"), StatusType::Offline);
        assert_eq!(parse("on-holiday"), StatusType::Other);
        assert_eq!(key(StatusType::Offline), None);
        assert_eq!(key(StatusType::Other), None);
    }

    #[test]
    fn others_show_a_dot_only_while_reachable() {
        assert_eq!(dot(Some("online")), Some(Colour::Online));
        assert_eq!(dot(Some("away")), Some(Colour::Away));
        assert_eq!(dot(Some("busy")), Some(Colour::Busy));
        assert_eq!(dot(Some("dnd")), Some(Colour::DoNotDisturb));
        assert_eq!(dot(Some("invisible")), None);
        assert_eq!(dot(Some("offline")), None);
        assert_eq!(dot(Some("something-new")), None);
        assert_eq!(dot(None), None);
    }

    #[test]
    fn busy_and_do_not_disturb_share_red_and_differ_by_the_bar() {
        assert_ne!(dot(Some("busy")), dot(Some("dnd")));
        let keys: std::collections::HashSet<&str> = Colour::ALL.iter().map(|colour| colour.key()).collect();
        assert_eq!(keys.len(), Colour::ALL.len());
        for dark in [false, true] {
            assert_eq!(Colour::Busy.fill(dark), Colour::DoNotDisturb.fill(dark), "both red");
        }
        for size in [6.0, 10.0, 12.0, 18.0] {
            assert_eq!(Colour::DoNotDisturb.mark(size), Some(Mark::Bar), "the bar at every size");
        }
        assert_eq!(Colour::Busy.mark(10.0), None);
    }

    /// WCAG's relative luminance of six hex digits.
    fn luminance(hex: &str) -> f64 {
        let channel = |at: usize| {
            let value = f64::from(u8::from_str_radix(&hex[at..at + 2], 16).unwrap()) / 255.0;
            if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * channel(0) + 0.7152 * channel(2) + 0.0722 * channel(4)
    }

    fn contrast(one: &str, other: &str) -> f64 {
        let (one, other) = (luminance(one), luminance(other));
        (one.max(other) + 0.05) / (one.min(other) + 0.05)
    }

    #[test]
    fn every_dot_reads_on_both_apps_backgrounds_and_its_mark_on_it() {
        // GNOME's window, sidebar and dialog backgrounds and the Mac's window and sidebar, light and dark.
        let light = ["ffffff", "fafafb", "ebebed", "ececec", "e5e5e5", "f2f2f7"];
        let dark = ["1e1e1e", "222226", "2e2e32", "36363a", "2b2b2b", "323232"];
        for colour in Colour::ALL {
            for (is_dark, backgrounds) in [(false, light), (true, dark)] {
                for background in backgrounds {
                    let ratio = contrast(colour.fill(is_dark), background);
                    assert!(ratio >= 3.0, "{colour:?} (dark {is_dark}) on {background}: {ratio:.2}");
                }
                if colour.mark(MARKS_FROM).is_some() {
                    let mark = contrast(colour.fill(is_dark), colour.glyph(is_dark));
                    assert!(mark >= 3.0, "{colour:?}'s mark (dark {is_dark}): {mark:.2}");
                }
            }
        }
    }

    #[test]
    fn large_dots_carry_a_mark_for_each_status() {
        assert_eq!(Colour::Online.mark(MARKS_FROM), Some(Mark::Check));
        assert_eq!(Colour::Away.mark(18.0), Some(Mark::Clock));
        assert_eq!(Colour::Busy.mark(18.0), Some(Mark::Handset));
        assert_eq!(Colour::DoNotDisturb.mark(18.0), Some(Mark::Bar));
        assert_eq!(Colour::Invisible.mark(18.0), None);
        assert_eq!(Colour::Online.mark(MARKS_FROM - 1.0), None, "a row's dot is colour and ring alone");
    }

    #[test]
    fn the_style_rules_colour_every_role_in_both_styles() {
        let css = css();
        for colour in Colour::ALL {
            assert!(css.contains(&format!(".status-dot.{} {{ background-color: #{};", colour.key(), colour.fill(false))));
            assert!(css.contains(&format!(".dark .status-dot.{} {{ background-color: #{};", colour.key(), colour.fill(true))));
        }
        assert_eq!(Colour::Away.words(), "Away");
        assert_eq!(Colour::DoNotDisturb.words(), "Do Not Disturb");
    }

    #[test]
    fn ones_own_invisible_is_a_grey_dot() {
        assert_eq!(own_dot(Some(StatusType::Invisible)), Some(Colour::Invisible));
        assert_eq!(own_dot(Some(StatusType::Busy)), Some(Colour::Busy));
        assert_eq!(own_dot(Some(StatusType::Offline)), None);
        assert_eq!(own_dot(Some(StatusType::Other)), None);
        assert_eq!(own_dot(None), None);
    }

    #[test]
    fn the_own_line_never_claims_online_before_it_is_known() {
        let connecting = Own::new(false, true, Some(StatusType::Online), None);
        assert_eq!(connecting.line(), "Connecting…");
        assert_eq!(connecting.dot(), None);
        assert_eq!(connecting.key(), None);
        let not_known = Own::new(true, true, None, Some("ignored"));
        assert_eq!(not_known.line(), "No status yet");
        assert_eq!(not_known.dot(), None);
        assert_eq!(not_known.key(), None);
    }

    #[test]
    fn a_server_without_statuses_says_so_and_offers_none() {
        let none = Own::new(true, false, Some(StatusType::Online), None);
        assert_eq!(none, Own::NotOffered);
        assert_eq!(none.line(), "No statuses on this server");
        assert_eq!((none.dot(), none.key()), (None, None));
        assert_eq!(Own::new(false, false, None, None), Own::Connecting, "not claimed before connecting");
    }

    #[test]
    fn the_own_line_has_the_status_and_its_message() {
        assert_eq!(Own::new(true, true, Some(StatusType::Away), None).line(), "Away");
        assert_eq!(Own::new(true, true, Some(StatusType::Away), Some("  ")).line(), "Away");
        let away = Own::new(true, true, Some(StatusType::Away), Some(" In a meeting "));
        assert_eq!(away.line(), "Away · In a meeting");
        assert_eq!(away.dot(), Some(Colour::Away));
        assert_eq!(away.key(), Some("away"));
        let other = Own::new(true, true, Some(StatusType::Other), None);
        assert_eq!(other.line(), "Another status");
        assert_eq!(other.key(), None);
    }
}
