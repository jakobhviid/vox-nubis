//! The texts a person sees, in their language (ARCHITECTURE.md, "Translations"). The core marks its texts and the
//! apps' with [`tr`], [`tr_in`] and [`tr_n`], and fills their values in with [`fill`], but holds no catalogs: each
//! platform hands it a [`Translator`] as it starts (Linux's reads the gettext catalogs, `vox_linux::i18n`), and
//! without one every text is its English.
//!
//! The English is the key, as gettext's `msgid`, with a context where one English text has two meanings, and
//! `{name}` marks a value filled in after the lookup, so a translation may move it. Every text carries a comment for
//! translators on the lines just above it (`// Translators: ...`) where its meaning is not plain from its words, which
//! `po/i18n.py extract` puts beside it in the catalogs.

use std::fmt::Display;
use std::sync::OnceLock;

/// A platform's catalogs: the translation of a text by its key (the English, or its context and the English joined
/// by U+0004, as gettext joins them), and of a plural by its English singular, in the form the language gives a
/// count. `None` where the catalog lacks it, which then shows in English.
#[derive(Clone, Copy)]
pub struct Translator {
    pub text: fn(&str) -> Option<&'static str>,
    pub plural: fn(&str, u64) -> Option<&'static str>,
}

static TRANSLATOR: OnceLock<Translator> = OnceLock::new();

/// Look every text up in `translator` from now on. Called once, first thing as the app starts, before a text is
/// looked up; a second call is ignored.
pub fn set_translator(translator: Translator) {
    let _ = TRANSLATOR.set(translator);
}

/// A text in the person's language, or its English where there is no translation. `{name}` placeholders are left
/// for [`fill`]. A table's text in a context (`to_translate_in!`) comes joined to it, and without a translation is
/// its English alone.
pub fn tr(text: &str) -> &str {
    TRANSLATOR.get().and_then(|translator| (translator.text)(text)).unwrap_or_else(|| english(text))
}

/// A text's English, without the context `to_translate_in!` joins to it.
fn english(text: &str) -> &str {
    text.split_once('\u{4}').map_or(text, |(_, english)| english)
}

/// A text whose English has more than one meaning, told apart by `context` (`tr_in("verb", "Pin")` beside Pinned the
/// heading): the translation of that meaning.
pub fn tr_in<'a>(context: &str, text: &'a str) -> &'a str {
    TRANSLATOR.get().and_then(|translator| (translator.text)(&format!("{context}\u{4}{text}"))).unwrap_or(text)
}

/// A text with a count in it, in the form the person's language gives `count`: `one` and `other` are English's, as
/// `tr_n("{count} person", "{count} people", count)`, and the caller fills in `{count}`.
pub fn tr_n<'a>(one: &'a str, other: &'a str, count: u64) -> &'a str {
    match TRANSLATOR.get().and_then(|translator| (translator.plural)(one, count)) {
        Some(translated) => translated,
        None if count == 1 => one,
        None => other,
    }
}

/// A text in a table, translated where it shows (with [`tr`] on the table's value): marks it for `po/i18n.py`, which
/// finds it here with its comment, and gives it back as it is.
pub const fn to_translate(text: &'static str) -> &'static str {
    text
}

/// A text in a table whose English has more than one meaning, told apart by its context: marks it for `po/i18n.py`
/// as [`to_translate`] does, and gives back the context and the text joined by U+0004, as gettext joins them, which
/// [`tr`] looks up where it shows.
#[macro_export]
macro_rules! to_translate_in {
    ($context:literal, $text:literal) => {
        concat!($context, "\u{4}", $text)
    };
}

/// A translated text with its `{name}` placeholders filled in, in one pass, so a value that itself holds braces
/// (a conversation named "{count}") is put in as it is. A placeholder without a value stays as written.
pub fn fill(text: &str, values: &[(&str, &dyn Display)]) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let value = after.find('}').and_then(|end| values.iter().find(|(name, _)| *name == &after[..end]).map(|found| (end, found.1)));
        match value {
            Some((end, value)) => {
                out.push_str(&value.to_string());
                rest = &after[end + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_filled_in_once() {
        assert_eq!(fill("Call in {name}", &[("name", &"Design")]), "Call in Design");
        assert_eq!(fill("{one} and {two}", &[("two", &"Bob"), ("one", &"{two}")]), "{two} and Bob");
        assert_eq!(fill("Hand {position} of {count}", &[("position", &2), ("count", &3)]), "Hand 2 of 3");
        assert_eq!(fill("{missing} stays, { alone", &[]), "{missing} stays, { alone");
    }

    #[test]
    fn english_without_a_translator() {
        assert_eq!(tr("Join"), "Join");
        assert_eq!(tr(crate::to_translate_in!("verb", "Pin")), "Pin");
        assert_eq!(tr_in("verb", "Pin"), "Pin");
        assert_eq!(tr_n("{count} person", "{count} people", 1), "{count} person");
        assert_eq!(tr_n("{count} person", "{count} people", 0), "{count} people");
        assert_eq!(to_translate("Files"), "Files");
    }
}
