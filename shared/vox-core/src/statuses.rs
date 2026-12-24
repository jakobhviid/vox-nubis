//! People's statuses as both apps show them (DESIGN.md, "The main window"): each status's words, whether it has a dot
//! on an avatar and the dot's colour role, the line beneath one's own name at the sidebar's foot, and what that line
//! says while one's status is not known yet. One copy, so the apps say and colour the same.
//!
//! **Rules.**
//! - Five statuses may be set (online, away, busy, do not disturb, invisible), in that order ([`SETTABLE`]); the
//!   server may also answer offline, or a status this version does not know ("Another status").
//! - Someone else's avatar has a dot for online, away, busy and do not disturb; none for offline, invisible (which
//!   others see as offline) or a status not known. One's own has a grey dot for invisible too, as only one sees it.
//! - Busy and do not disturb are told apart: busy in orange, do not disturb in red ([`Colour`]).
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

/// A status dot's colour, as a role each app maps to its own palette: Linux to GNOME's green, yellow, orange, red and
/// grey (`style.css`, `.status-dot`), the Mac to the system's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Colour {
    Online,
    Away,
    Busy,
    DoNotDisturb,
    /// One's own invisible status: grey.
    Invisible,
}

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

    /// The line beneath one's name: "Away", "Away · In a meeting", "Connecting…" or "No status yet".
    pub fn line(&self) -> String {
        match self {
            // Translators: beneath one's name at the sidebar's foot, before the app has connected.
            Own::Connecting => tr("Connecting…").to_string(),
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn busy_and_do_not_disturb_have_their_own_colours() {
        assert_ne!(dot(Some("busy")), dot(Some("dnd")));
        let keys: std::collections::HashSet<&str> = Colour::ALL.iter().map(|colour| colour.key()).collect();
        assert_eq!(keys.len(), Colour::ALL.len());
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
