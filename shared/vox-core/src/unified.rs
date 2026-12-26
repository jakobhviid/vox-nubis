//! Settings unified across accounts (ROADMAP.md, "Settings unified as far as they can be"; SPEC.md, "More than one
//! account"): the app's value is the preference, and a change made in Vox Nubis goes to every account whose server has
//! the setting (`store::app::AppStore::set_talk_setting`). The app's settings in `settings.json` are one already; these
//! are Talk's own settings, kept on each server: Share Read Status, Share When You Are Typing and Unarchive on New
//! Messages.
//!
//! - **The app's value** ([`app_values`]): the one last set in Vox Nubis (`Settings::talk`, [`TalkPreferences`]), else
//!   the first account's.
//! - **An account added gets the app's values** ([`to_give`]), as part of the person's adding it, with a notice that
//!   names what changed ([`notice`]) and Undo, which gives it its own values back.
//! - **A value changed elsewhere is not fought:** nothing writes on observing; the rows say on which accounts a value
//!   differs ([`differs`]), and the next change made here goes to all again.
//! - **What cannot be one** stays per account: a path on one server (the attachments folder), and what a server lacks
//!   (its rows show where any account has it, and the fan-out skips the others).

use serde::{Deserialize, Serialize};
use talk_api::capabilities::TalkCapabilities;
use talk_api::settings::{TalkSetting, Unarchive};

use crate::i18n::{fill, to_translate, tr};
use crate::settings_rows::{SettingId, SettingRow, Shown};

/// What the person last set in Vox Nubis of Talk's settings for all, each none until set here.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct TalkPreferences {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub share_read_status: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub share_typing: Option<bool>,
    /// Unarchive on New Messages: `never`, `mention` or `always` (`Unarchive::key`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unarchive: Option<String>,
}

impl TalkPreferences {
    /// A setting changed in Vox Nubis: it is the app's value from now on. The attachments folder is one server's, and
    /// is not kept.
    pub fn remember(&mut self, setting: &TalkSetting) {
        match setting {
            TalkSetting::ReadPrivacyPrivate(private) => self.share_read_status = Some(!private),
            TalkSetting::TypingPrivacyPrivate(private) => self.share_typing = Some(!private),
            TalkSetting::Unarchive(choice) => self.unarchive = Some(choice.key().to_owned()),
            TalkSetting::AttachmentFolder(_) | TalkSetting::PlaySounds(_) => {}
        }
    }
}

/// An account's values of Talk's settings for all, each none where its server lacks the setting.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TalkValues {
    pub share_read_status: Option<bool>,
    pub share_typing: Option<bool>,
    pub unarchive: Option<Unarchive>,
}

impl TalkValues {
    /// From the account's capabilities, each where its server has the catalog's feature for it.
    pub fn of(talk: &TalkCapabilities) -> Self {
        let offered = |id: SettingId| match SettingRow::of(id).shown {
            Shown::TalkFeature(feature) => talk.has(feature),
            _ => true,
        };
        Self {
            share_read_status: offered(SettingId::ShareReadStatus).then_some(!talk.chat.read_privacy_private),
            share_typing: offered(SettingId::ShareTyping).then_some(!talk.chat.typing_privacy_private),
            unarchive: talk.unarchive(),
        }
    }

    /// The settings these values set, each one the server has.
    fn settings(&self) -> Vec<TalkSetting> {
        let mut settings = Vec::new();
        if let Some(shared) = self.share_read_status {
            settings.push(TalkSetting::ReadPrivacyPrivate(!shared));
        }
        if let Some(shared) = self.share_typing {
            settings.push(TalkSetting::TypingPrivacyPrivate(!shared));
        }
        if let Some(choice) = self.unarchive {
            settings.push(TalkSetting::Unarchive(choice));
        }
        settings
    }
}

/// The app's values: each the one last set in Vox Nubis, else the first account's (`first`).
pub fn app_values(kept: &TalkPreferences, first: Option<&TalkValues>) -> TalkValues {
    let first = first.copied().unwrap_or_default();
    TalkValues {
        share_read_status: kept.share_read_status.or(first.share_read_status),
        share_typing: kept.share_typing.or(first.share_typing),
        unarchive: kept.unarchive.as_deref().and_then(Unarchive::parse).or(first.unarchive),
    }
}

/// What an account given the app's values changes: each setting its server has whose value differs, with the value
/// it had, which Undo gives back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Given {
    pub setting: TalkSetting,
    pub before: TalkSetting,
}

/// What the account (`account`'s values) is given to match the app (`app`).
pub fn to_give(app: &TalkValues, account: &TalkValues) -> Vec<Given> {
    let mut given = Vec::new();
    if let (Some(wanted), Some(had)) = (app.share_read_status, account.share_read_status) {
        if wanted != had {
            given.push(Given { setting: TalkSetting::ReadPrivacyPrivate(!wanted), before: TalkSetting::ReadPrivacyPrivate(!had) });
        }
    }
    if let (Some(wanted), Some(had)) = (app.share_typing, account.share_typing) {
        if wanted != had {
            given.push(Given { setting: TalkSetting::TypingPrivacyPrivate(!wanted), before: TalkSetting::TypingPrivacyPrivate(!had) });
        }
    }
    if let (Some(wanted), Some(had)) = (app.unarchive, account.unarchive) {
        if wanted != had {
            given.push(Given { setting: TalkSetting::Unarchive(wanted), before: TalkSetting::Unarchive(had) });
        }
    }
    given
}

/// The words of Unarchive on New Messages' choices, as Preferences and Settings name them.
pub const UNARCHIVE_WORDS: [(Unarchive, &str); 3] = [
    // Translators: the choices of Unarchive on New Messages: never, when one is mentioned, or for any message.
    (Unarchive::Never, to_translate("Off")),
    (Unarchive::Mention, to_translate("Mentions Only")),
    (Unarchive::Always, to_translate("All Messages")),
];

/// A setting with its value, as the notice names it: "Share Read Status: Off".
fn worded(setting: &TalkSetting) -> Option<String> {
    let (id, value) = match setting {
        // Translators: a switch's value in the notice that lists the settings an added account took: on or off.
        TalkSetting::ReadPrivacyPrivate(private) => (SettingId::ShareReadStatus, if *private { tr("Off") } else { tr("On") }),
        TalkSetting::TypingPrivacyPrivate(private) => (SettingId::ShareTyping, if *private { tr("Off") } else { tr("On") }),
        TalkSetting::Unarchive(choice) => (SettingId::UnarchiveOnNewMessages, UNARCHIVE_WORDS.iter().find(|(known, _)| known == choice).map_or("", |(_, words)| tr(words))),
        TalkSetting::AttachmentFolder(_) | TalkSetting::PlaySounds(_) => return None,
    };
    // Translators: one setting in the notice that lists the settings an added account took: {setting} is its name
    // ("Share Read Status"), {value} its value ("Off").
    Some(fill(tr("{setting}: {value}"), &[("setting", &SettingRow::of(id).title(false)), ("value", &value)]))
}

/// The notice after an account was given the app's values: "Work now has your settings: Share Read Status: Off,
/// Unarchive on New Messages: Mentions Only." None where nothing changed.
pub fn notice(label: &str, given: &[Given]) -> Option<String> {
    let changes: Vec<String> = given.iter().filter_map(|given| worded(&given.setting)).collect();
    if changes.is_empty() {
        return None;
    }
    // Translators: a notice after an account was added, with Undo: it took the settings the other accounts have. {account}
    // is its label or name ("Work"), {changes} the settings with their values, comma separated.
    Some(fill(tr("{account} now has your settings: {changes}"), &[("account", &label), ("changes", &changes.join(", "))]))
}

/// Which accounts' values differ from the app's, per setting: each account's label where its value is another.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Differs {
    pub share_read_status: Vec<String>,
    pub share_typing: Vec<String>,
    pub unarchive: Vec<String>,
}

/// Where `accounts` (each its label and values) differ from the app's values.
pub fn differs(app: &TalkValues, accounts: &[(String, TalkValues)]) -> Differs {
    let mut differs = Differs::default();
    for (label, values) in accounts {
        if values.share_read_status.is_some() && values.share_read_status != app.share_read_status {
            differs.share_read_status.push(label.clone());
        }
        if values.share_typing.is_some() && values.share_typing != app.share_typing {
            differs.share_typing.push(label.clone());
        }
        if values.unarchive.is_some() && values.unarchive != app.unarchive {
            differs.unarchive.push(label.clone());
        }
    }
    differs
}

/// A row's line naming the accounts whose value differs ("Differs on Work"); none where all agree.
pub fn differs_line(labels: &[String]) -> Option<String> {
    // Translators: under one of Talk's settings in Preferences, where the setting was changed elsewhere on some
    // accounts: {accounts} is their labels, comma separated ("Work, Home").
    (!labels.is_empty()).then(|| fill(tr("Differs on {accounts}"), &[("accounts", &labels.join(", "))]))
}

/// Every setting of `values` the server has, for giving them all back.
pub fn all_settings(values: &TalkValues) -> Vec<TalkSetting> {
    values.settings()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(read: Option<bool>, typing: Option<bool>, unarchive: Option<Unarchive>) -> TalkValues {
        TalkValues { share_read_status: read, share_typing: typing, unarchive }
    }

    #[test]
    fn the_app_value_is_the_one_set_here_else_the_first_accounts() {
        let first = values(Some(true), Some(false), Some(Unarchive::Always));
        assert_eq!(app_values(&TalkPreferences::default(), Some(&first)), first);
        let mut kept = TalkPreferences::default();
        kept.remember(&TalkSetting::ReadPrivacyPrivate(true));
        kept.remember(&TalkSetting::Unarchive(Unarchive::Mention));
        kept.remember(&TalkSetting::AttachmentFolder("/Talk".into()));
        assert_eq!(app_values(&kept, Some(&first)), values(Some(false), Some(false), Some(Unarchive::Mention)));
        assert_eq!(serde_json::to_string(&kept).unwrap(), r#"{"shareReadStatus":false,"unarchive":"mention"}"#);
    }

    #[test]
    fn an_added_account_is_given_what_differs_and_its_server_has_and_undo_gives_its_own_back() {
        let app = values(Some(false), Some(true), Some(Unarchive::Mention));
        // Typing alike; its server lacks read status; Unarchive differs.
        let added = values(None, Some(true), Some(Unarchive::Always));
        let given = to_give(&app, &added);
        assert_eq!(given, [Given { setting: TalkSetting::Unarchive(Unarchive::Mention), before: TalkSetting::Unarchive(Unarchive::Always) }]);
        assert_eq!(notice("Work", &given).as_deref(), Some("Work now has your settings: Unarchive on New Messages: Mentions Only"));
        assert!(to_give(&app, &app).is_empty() && notice("Work", &[]).is_none());
        let both = to_give(&app, &values(Some(true), Some(false), None));
        assert_eq!(notice("Home", &both).as_deref(), Some("Home now has your settings: Share Read Status: Off, Share When You Are Typing: On"));
    }

    #[test]
    fn the_rows_name_the_accounts_that_differ() {
        let app = values(Some(true), Some(true), Some(Unarchive::Always));
        let accounts = [("Home".to_owned(), app), ("Work".to_owned(), values(Some(false), None, Some(Unarchive::Always)))];
        let found = differs(&app, &accounts);
        assert_eq!((found.share_read_status.as_slice(), found.share_typing.is_empty(), found.unarchive.is_empty()), (["Work".to_owned()].as_slice(), true, true));
        assert_eq!(differs_line(&found.share_read_status).as_deref(), Some("Differs on Work"));
        assert_eq!(differs_line(&[]), None);
    }
}
