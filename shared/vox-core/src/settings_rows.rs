//! The settings Go To finds by name (`docs/palette.md`, "Settings rows"): one row per setting a person would search
//! for in Preferences (Linux) or Settings (the Mac), with its page, its title as the row shows it, a few keywords, and
//! the platforms it is on. Data only: each app names its own rows by these ids (Linux's `preferences.rs`), opens its
//! window at one, and decides whether a row shows now ([`Shown`]).
//!
//! The titles are the rows' own texts, so a translation changes both at once. Keywords follow the palette's rules for
//! aliases: real words people use for the setting, at most three, none shorter than three letters, translated as one
//! text per row (comma separated), and never another row's title or keyword.

use crate::i18n::{to_translate, tr};

/// Where an app is built: a row is on the platforms whose window shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Platform {
    Linux,
    Mac,
}

const LINUX: &[Platform] = &[Platform::Linux];
const BOTH: &[Platform] = &[Platform::Linux, Platform::Mac];

/// A page of Preferences: Linux's sidebar, in its order. The Mac's tabs reuse them (Accounts, Audio and Video and its
/// General-first order are the Mac's to name, M3 step 9).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Account,
    General,
    Notifications,
    Calls,
    Appearance,
    Privacy,
}

impl Page {
    pub const ALL: [Page; 6] = [Page::Account, Page::General, Page::Notifications, Page::Calls, Page::Appearance, Page::Privacy];

    /// Its stable name: Linux's stack page and the toast's "Change…" (`preferences::show_page`).
    pub fn key(self) -> &'static str {
        match self {
            Page::Account => "account",
            Page::General => "general",
            Page::Notifications => "notifications",
            Page::Calls => "calls",
            Page::Appearance => "appearance",
            Page::Privacy => "privacy",
        }
    }

    /// Its title in English, as the sidebar shows it once translated.
    pub fn english(self) -> &'static str {
        match self {
            // Translators: the pages of Preferences, in its sidebar.
            Page::Account => to_translate("Account"),
            Page::General => to_translate("General"),
            Page::Notifications => to_translate("Notifications"),
            Page::Calls => to_translate("Calls"),
            Page::Appearance => to_translate("Appearance"),
            Page::Privacy => to_translate("Privacy"),
        }
    }

    /// Its title, translated: the detail Go To shows beside a row ("Start at Login · General").
    pub fn title(self) -> &'static str {
        tr(self.english())
    }
}

/// A group of rows in Preferences, by its title as the window shows it, translated with [`Group::title`]. The window
/// titles the group with it too, so the two say the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    pub title: &'static str,
    /// The title on KDE Plasma, where the place is named otherwise.
    pub plasma_title: Option<&'static str>,
}

impl Group {
    /// The title on this desktop, translated.
    pub fn title(&self, on_plasma: bool) -> &'static str {
        tr(match self.plasma_title {
            Some(title) if on_plasma => title,
            _ => self.title,
        })
    }
}

/// Notifications' sounds: New Messages and Incoming Calls.
// Translators: a group in Preferences, Notifications: the sounds for new messages and incoming calls.
pub const SOUNDS: Group = Group { title: to_translate("Sounds"), plasma_title: None };

/// The app's icon in the top bar (KDE Plasma's system tray): whether it shows, and in colour.
// Translators: Preferences' group for the app's icon in GNOME's top bar, and in KDE Plasma's system tray.
pub const TOP_BAR_ICON: Group = Group { title: to_translate("Top Bar Icon"), plasma_title: Some(to_translate("System Tray Icon")) };

/// When a row shows, beyond its platform: each app decides it from what it knows (Linux: `preferences::shows`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shown {
    Always,
    /// While an account is signed in.
    SignedIn,
    /// While some server certificate is trusted by hand.
    TrustedCertificates,
    /// Where the platform lets the app choose its icon (not in a Flatpak).
    AppIconChoice,
    /// Where the server has Talk's `unarchive` setting.
    UnarchiveSetting,
    /// Where the server has this Talk feature (`chat-read-status`, `typing-privacy`).
    TalkFeature(&'static str),
    /// Where the system has the spell checker (libspelling, on Linux).
    SpellChecker,
}

macro_rules! setting_ids {
    ($($variant:ident = $key:literal,)*) => {
        /// A setting's stable id. Its [`key`](SettingId::key) names the row's widget and is the palette's entry id
        /// (`set:<key>`) and the action's parameter (`app.preferences-row`), so it never changes once released.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum SettingId {
            $($variant,)*
        }

        impl SettingId {
            /// Every id, in the catalog's order.
            pub const ALL: &'static [SettingId] = &[$(SettingId::$variant,)*];

            pub fn key(self) -> &'static str {
                match self {
                    $(SettingId::$variant => $key,)*
                }
            }

            pub fn parse(key: &str) -> Option<SettingId> {
                match key {
                    $($key => Some(SettingId::$variant),)*
                    _ => None,
                }
            }
        }
    };
}

setting_ids! {
    SignOut = "sign-out",
    TrustedCertificates = "trusted-certificates",
    RunInBackground = "run-in-background",
    StartAtLogin = "start-at-login",
    SendPicturesSmaller = "send-pictures-smaller",
    LinkPreviews = "link-previews",
    CheckSpelling = "check-spelling",
    UnarchiveOnNewMessages = "unarchive-on-new-messages",
    CountEveryUnread = "count-every-unread",
    ShowNotifications = "show-notifications",
    MessageSound = "message-sound",
    CallSound = "call-sound",
    EchoCancellation = "echo-cancellation",
    NoiseSuppression = "noise-suppression",
    PushToTalk = "push-to-talk",
    Microphone = "microphone",
    Speakers = "speakers",
    Camera = "camera",
    PeopleStrip = "people-strip",
    AppIcon = "app-icon",
    ShowInTopBar = "show-in-top-bar",
    TopBarIconColour = "top-bar-icon-colour",
    ShareReadStatus = "share-read-status",
    ShareTyping = "share-typing",
    ForgetGoTo = "forget-go-to",
}

/// A setting Go To finds: its id, page, title, keywords and platforms.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SettingRow {
    pub id: SettingId,
    pub page: Page,
    /// The row's title in English (Linux's, on GNOME), translated with [`SettingRow::title`].
    pub title: &'static str,
    /// The title on KDE Plasma, where the place is named otherwise (the system tray for the top bar).
    pub plasma_title: Option<&'static str>,
    /// The group it is in, named where the title says little alone ("Colour" is the top bar icon's): Go To shows it
    /// before the page. Linux's groups; the Mac's Settings name theirs when they come (M3 step 9).
    pub group: Option<Group>,
    /// Its keywords in English, comma separated, translated as one text ([`SettingRow::keywords`]).
    pub keywords: Option<&'static str>,
    pub platforms: &'static [Platform],
    pub shown: Shown,
}

impl SettingRow {
    /// The row for an id.
    pub fn of(id: SettingId) -> &'static SettingRow {
        ROWS.iter().find(|row| row.id == id).expect("every id has a row (`every_id_has_one_row`)")
    }

    /// The title in English on this desktop: matched in a translated app too (the palette's `other_title`).
    pub fn english(&self, on_plasma: bool) -> &'static str {
        match self.plasma_title {
            Some(title) if on_plasma => title,
            _ => self.title,
        }
    }

    /// The title as the row shows it on this desktop, translated.
    pub fn title(&self, on_plasma: bool) -> &'static str {
        tr(self.english(on_plasma))
    }

    /// Its group's title on this desktop, translated, where the row names it (`group`).
    pub fn group(&self, on_plasma: bool) -> Option<&'static str> {
        self.group.map(|group| group.title(on_plasma))
    }

    /// The keywords in the person's language, each trimmed; none for a row without.
    pub fn keywords(&self) -> Vec<&'static str> {
        self.keywords.map_or_else(Vec::new, |keywords| tr(keywords).split(',').map(str::trim).filter(|word| !word.is_empty()).collect())
    }

    pub fn is_on(&self, platform: Platform) -> bool {
        self.platforms.contains(&platform)
    }
}

/// The rows on one platform, in the catalog's order (page by page, as the window shows them).
pub fn rows_on(platform: Platform) -> impl Iterator<Item = &'static SettingRow> {
    ROWS.iter().filter(move |row| row.is_on(platform))
}

/// Every setting Go To finds, page by page in the window's order. The Mac's own rows (Stay in the Dock without a
/// Window, Ring in a Panel, Video Effects…) and its own titles (Open at Login, Show in Menu Bar) come with its
/// Settings (M3 step 9); the Mac's platforms here follow `docs/mac-design.md`, "Settings".
pub const ROWS: &[SettingRow] = &[
    SettingRow {
        id: SettingId::SignOut,
        page: Page::Account,
        title: to_translate("Sign Out…"),
        plasma_title: None,
        group: None,
        // Translators: words that find a setting in Go To (the palette), comma separated: at most three, each a word
        // people use for it and at least three letters, never another setting's name. Here: Sign Out….
        keywords: Some(crate::to_translate_in!("keywords", "log out, logout")),
        platforms: BOTH,
        shown: Shown::SignedIn,
    },
    SettingRow {
        id: SettingId::TrustedCertificates,
        page: Page::Account,
        // Translators: a group in Preferences listing the servers' certificates one trusted by hand.
        title: to_translate("Trusted Certificates"),
        plasma_title: None,
        group: None,
        // Translators: words that find Trusted Certificates in Go To, comma separated, as for Sign Out….
        keywords: Some(crate::to_translate_in!("keywords", "fingerprint, ssl, tls")),
        platforms: BOTH,
        shown: Shown::TrustedCertificates,
    },
    SettingRow {
        id: SettingId::RunInBackground,
        page: Page::General,
        title: to_translate("Run in Background"),
        plasma_title: None,
        group: None,
        // Translators: words that find Run in Background in Go To, comma separated, as for Sign Out….
        keywords: Some(crate::to_translate_in!("keywords", "keep running")),
        platforms: LINUX,
        shown: Shown::Always,
    },
    SettingRow {
        id: SettingId::StartAtLogin,
        page: Page::General,
        title: to_translate("Start at Login"),
        plasma_title: None,
        group: None,
        // Translators: words that find Start at Login in Go To, comma separated, as for Sign Out….
        keywords: Some(crate::to_translate_in!("keywords", "autostart, startup, boot")),
        platforms: BOTH,
        shown: Shown::Always,
    },
    SettingRow {
        id: SettingId::SendPicturesSmaller,
        page: Page::General,
        title: to_translate("Send Pictures Smaller"),
        plasma_title: None,
        group: None,
        // Translators: words that find Send Pictures Smaller in Go To, comma separated, as for Sign Out….
        keywords: Some(crate::to_translate_in!("keywords", "photos, resize, location")),
        platforms: BOTH,
        shown: Shown::Always,
    },
    SettingRow {
        id: SettingId::LinkPreviews,
        page: Page::General,
        // Translators: a switch in Preferences: where the server makes no preview of a link in a message, this
        // computer fetches the page itself.
        title: to_translate("Look Up Link Previews Here"),
        plasma_title: None,
        group: None,
        // Translators: words that find Look Up Link Previews Here in Go To, comma separated, as for Sign Out….
        keywords: Some(crate::to_translate_in!("keywords", "url, thumbnail")),
        platforms: BOTH,
        shown: Shown::Always,
    },
    SettingRow {
        id: SettingId::CheckSpelling,
        page: Page::General,
        // Translators: a switch in Preferences: misspelt words in the message field are underlined, with corrections
        // in its menu. GNOME's own apps name it so.
        title: to_translate("Check Spelling"),
        plasma_title: None,
        group: None,
        // Translators: words that find Check Spelling in Go To, comma separated, as for Sign Out….
        keywords: Some(crate::to_translate_in!("keywords", "spellcheck, dictionary, typos")),
        platforms: LINUX,
        shown: Shown::SpellChecker,
    },
    SettingRow {
        id: SettingId::UnarchiveOnNewMessages,
        page: Page::General,
        // Translators: a choice in Preferences: whether an archived conversation comes back to the list when a
        // message arrives in it.
        title: to_translate("Unarchive on New Messages"),
        plasma_title: None,
        group: None,
        // "archive" and "archived" are the Archive command's and the Archived place's; the title's word start finds it.
        keywords: None,
        platforms: BOTH,
        shown: Shown::UnarchiveSetting,
    },
    SettingRow {
        id: SettingId::CountEveryUnread,
        page: Page::General,
        // Translators: a switch in Preferences: the badge on the list's Archived row counts every archived
        // conversation with unread messages.
        title: to_translate("Count Every Unread Conversation"),
        plasma_title: None,
        group: None,
        // Translators: words that find Count Every Unread Conversation in Go To, comma separated, as for Sign Out….
        keywords: Some(crate::to_translate_in!("keywords", "badge, counter")),
        platforms: BOTH,
        shown: Shown::Always,
    },
    SettingRow {
        id: SettingId::ShowNotifications,
        page: Page::Notifications,
        title: to_translate("Show Notifications"),
        plasma_title: None,
        group: None,
        // Translators: words that find Show Notifications in Go To, comma separated, as for Sign Out….
        keywords: Some(crate::to_translate_in!("keywords", "alerts, banners")),
        platforms: BOTH,
        shown: Shown::Always,
    },
    SettingRow {
        id: SettingId::MessageSound,
        page: Page::Notifications,
        // Translators: the sounds in Preferences: for new messages and for incoming calls.
        title: to_translate("New Messages"),
        plasma_title: None,
        group: Some(SOUNDS),
        // Translators: words that find the sound for New Messages in Go To, comma separated, as for Sign Out….
        keywords: Some(crate::to_translate_in!("keywords", "sound, chime")),
        platforms: LINUX,
        shown: Shown::Always,
    },
    SettingRow {
        id: SettingId::CallSound,
        page: Page::Notifications,
        title: to_translate("Incoming Calls"),
        plasma_title: None,
        group: Some(SOUNDS),
        // Translators: words that find the sound for Incoming Calls in Go To, comma separated, as for Sign Out…
        // ("ring" is Start Call's).
        keywords: Some(crate::to_translate_in!("keywords", "ringtone")),
        platforms: BOTH,
        shown: Shown::Always,
    },
    SettingRow {
        id: SettingId::EchoCancellation,
        page: Page::Calls,
        // Translators: a switch in Preferences, Calls: removing the speakers' sound from what the microphone picks up.
        title: to_translate("Echo Cancellation"),
        plasma_title: None,
        group: None,
        // Translators: words that find Echo Cancellation in Go To, comma separated, as for Sign Out….
        keywords: Some(crate::to_translate_in!("keywords", "feedback")),
        platforms: LINUX,
        shown: Shown::Always,
    },
    SettingRow {
        id: SettingId::NoiseSuppression,
        page: Page::Calls,
        title: to_translate("Noise Suppression"),
        plasma_title: None,
        group: None,
        // Translators: words that find Noise Suppression in Go To, comma separated, as for Sign Out….
        keywords: Some(crate::to_translate_in!("keywords", "denoise")),
        platforms: BOTH,
        shown: Shown::Always,
    },
    SettingRow {
        id: SettingId::PushToTalk,
        page: Page::Calls,
        // Translators: a switch in Preferences: while muted in a call, holding the Space key turns the microphone on.
        title: to_translate("Push to Talk"),
        plasma_title: None,
        group: None,
        // Translators: words that find Push to Talk in Go To, comma separated, as for Sign Out….
        keywords: Some(crate::to_translate_in!("keywords", "ptt, spacebar")),
        platforms: BOTH,
        shown: Shown::Always,
    },
    SettingRow {
        id: SettingId::Microphone,
        page: Page::Calls,
        title: to_translate("Microphone"),
        plasma_title: None,
        group: None,
        // Translators: words that find Microphone in Go To, comma separated, as for Sign Out….
        keywords: Some(crate::to_translate_in!("keywords", "mic, input")),
        platforms: BOTH,
        shown: Shown::Always,
    },
    SettingRow {
        id: SettingId::Speakers,
        page: Page::Calls,
        title: to_translate("Speakers"),
        plasma_title: None,
        group: None,
        // Translators: words that find Speakers in Go To, comma separated, as for Sign Out….
        keywords: Some(crate::to_translate_in!("keywords", "headphones, headset, output")),
        platforms: BOTH,
        shown: Shown::Always,
    },
    SettingRow {
        id: SettingId::Camera,
        page: Page::Calls,
        title: to_translate("Camera"),
        plasma_title: None,
        group: None,
        // Translators: words that find Camera in Go To, comma separated, as for Sign Out….
        keywords: Some(crate::to_translate_in!("keywords", "webcam")),
        platforms: BOTH,
        shown: Shown::Always,
    },
    SettingRow {
        id: SettingId::PeopleStrip,
        page: Page::Calls,
        // Translators: a choice in Preferences: where the row of participants' tiles goes while a shared screen fills
        // the call.
        title: to_translate("People Strip"),
        plasma_title: None,
        group: None,
        // Translators: words that find People Strip in Go To, comma separated, as for Sign Out….
        keywords: Some(crate::to_translate_in!("keywords", "layout, tiles, filmstrip")),
        platforms: BOTH,
        shown: Shown::Always,
    },
    SettingRow {
        id: SettingId::AppIcon,
        page: Page::Appearance,
        title: to_translate("App Icon"),
        plasma_title: None,
        group: None,
        // Translators: words that find App Icon in Go To, comma separated, as for Sign Out….
        keywords: Some(crate::to_translate_in!("keywords", "logo")),
        platforms: BOTH,
        shown: Shown::AppIconChoice,
    },
    SettingRow {
        id: SettingId::ShowInTopBar,
        page: Page::Appearance,
        // Translators: the switch that shows the app's icon in GNOME's top bar, in Preferences.
        title: to_translate("Show in Top Bar"),
        // Translators: the switch that shows the app's icon in KDE Plasma's system tray, in Preferences.
        plasma_title: Some(to_translate("Show in System Tray")),
        group: None,
        // Translators: words that find Show in Top Bar in Go To, comma separated, as for Sign Out….
        keywords: Some(crate::to_translate_in!("keywords", "tray, indicator, panel")),
        platforms: BOTH,
        shown: Shown::Always,
    },
    SettingRow {
        id: SettingId::TopBarIconColour,
        page: Page::Appearance,
        // Translators: a switch: the top bar's icon in its own colour rather than the bar's.
        title: to_translate("Colour"),
        plasma_title: None,
        group: Some(TOP_BAR_ICON),
        // Translators: words that find the top bar icon's Colour in Go To, comma separated, as for Sign Out….
        keywords: Some(crate::to_translate_in!("keywords", "color, monochrome")),
        platforms: BOTH,
        shown: Shown::Always,
    },
    SettingRow {
        id: SettingId::ShareReadStatus,
        page: Page::Privacy,
        // Translators: switches in Preferences, Privacy: sharing one's own read status, or typing, is also seeing the
        // others'.
        title: to_translate("Share Read Status"),
        plasma_title: None,
        group: None,
        // Translators: words that find Share Read Status in Go To, comma separated, as for Sign Out….
        keywords: Some(crate::to_translate_in!("keywords", "read receipts, seen")),
        platforms: BOTH,
        shown: Shown::TalkFeature("chat-read-status"),
    },
    SettingRow {
        id: SettingId::ShareTyping,
        page: Page::Privacy,
        title: to_translate("Share When You Are Typing"),
        plasma_title: None,
        group: None,
        keywords: None,
        platforms: BOTH,
        shown: Shown::TalkFeature("typing-privacy"),
    },
    SettingRow {
        id: SettingId::ForgetGoTo,
        page: Page::Privacy,
        // Translators: a button's row in Preferences, Privacy: empties the order Go To (the palette, Ctrl+K) learned
        // from what was picked in it.
        title: to_translate("Forget What Go To Has Learned"),
        plasma_title: None,
        group: None,
        // Translators: words that find Forget What Go To Has Learned in Go To, comma separated, as for Sign Out….
        keywords: Some(crate::to_translate_in!("keywords", "history, clear, palette")),
        platforms: BOTH,
        shown: Shown::Always,
    },
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn every_id_has_one_row() {
        let ids: Vec<SettingId> = ROWS.iter().map(|row| row.id).collect();
        assert_eq!(ids, SettingId::ALL, "one row per id, in the ids' order");
        for id in SettingId::ALL {
            assert_eq!(SettingId::parse(id.key()), Some(*id));
            assert_eq!(SettingRow::of(*id).id, *id);
        }
        assert_eq!(SettingId::parse("set:start-at-login"), None);
    }

    #[test]
    fn rows_follow_the_pages_order() {
        let pages: Vec<usize> = ROWS.iter().map(|row| Page::ALL.iter().position(|page| *page == row.page).unwrap()).collect();
        assert!(pages.is_sorted(), "page by page, as the window shows them: {pages:?}");
        assert!(ROWS.iter().all(|row| !row.platforms.is_empty()));
    }

    /// The palette's alias rules (`docs/palette.md`, "Aliases"): real words, at most three, three letters or more, and
    /// never another row's title or keyword.
    #[test]
    fn keywords_follow_the_alias_rules() {
        let titles: BTreeSet<String> = ROWS.iter().flat_map(|row| [Some(row.title), row.plasma_title]).flatten().map(str::to_lowercase).collect();
        let mut seen = BTreeSet::new();
        for row in ROWS {
            let keywords = row.keywords();
            assert!(keywords.len() <= 3, "{:?} has more than three keywords", row.id);
            if row.keywords.is_some() {
                assert!(!keywords.is_empty(), "{:?} has an empty keyword text", row.id);
            }
            for keyword in keywords {
                let lower = keyword.to_lowercase();
                assert!(lower.chars().count() >= 3, "{keyword:?} is shorter than three letters");
                assert!(!titles.contains(&lower), "{keyword:?} is a title");
                assert!(seen.insert(lower), "{keyword:?} is on two rows");
            }
        }
    }

    #[test]
    fn titles_and_keywords_in_english_without_a_translator() {
        let login = SettingRow::of(SettingId::StartAtLogin);
        assert_eq!(login.title(false), "Start at Login");
        assert_eq!(login.keywords(), ["autostart", "startup", "boot"]);
        assert_eq!(login.page.title(), "General");
        let tray = SettingRow::of(SettingId::ShowInTopBar);
        assert_eq!((tray.title(false), tray.title(true)), ("Show in Top Bar", "Show in System Tray"));
        assert!(SettingRow::of(SettingId::ShareTyping).keywords().is_empty());
        let colour = SettingRow::of(SettingId::TopBarIconColour);
        assert_eq!((colour.group(false), colour.group(true)), (Some("Top Bar Icon"), Some("System Tray Icon")));
        assert_eq!(SettingRow::of(SettingId::MessageSound).group(false), Some("Sounds"));
        assert_eq!(login.group(false), None);
        assert!(rows_on(Platform::Mac).all(|row| row.id != SettingId::RunInBackground));
        assert_eq!(rows_on(Platform::Linux).count(), ROWS.len());
    }
}
