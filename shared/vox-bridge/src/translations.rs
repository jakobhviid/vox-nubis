//! The core's texts in the Mac's language (ARCHITECTURE.md, "Translations"). The core marks its texts and asks the
//! platform's [`Translator`] for each, which hands out `&'static str`; the Mac's tables are read by Swift (its
//! `Translation`, over the `VoxNubis` tables `po/i18n.py apple` writes from the same catalogs Linux reads), so the
//! translator here asks Swift's lookup through a callback and keeps each translated text once, for the rest of the
//! run. The app installs its lookup first thing, before a text is looked up ([`set_text_lookup`]).

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use vox_core::i18n::{set_translator, Translator};

/// The Mac's tables, as Swift reads them for its own texts: `None` where a table lacks the text, which then shows in
/// English.
#[uniffi::export(with_foreign)]
pub trait TextLookup: Send + Sync {
    /// The translation of the text keyed `key`: the English, or its context and the English joined by U+0004.
    fn text(&self, key: String) -> Option<String>;
    /// The form a count of `count` takes of the plural whose English singular is `one`, its `{count}` left in.
    fn plural(&self, one: String, count: u64) -> Option<String>;
}

static LOOKUP: OnceLock<Arc<dyn TextLookup>> = OnceLock::new();

/// The answers so far, by key: the language does not change while the app runs, so each text is asked once.
static TEXTS: OnceLock<Mutex<HashMap<String, Option<&'static str>>>> = OnceLock::new();

/// Every translated text handed out, each kept once: a plural's forms come back the same for many counts.
static KEPT: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();

/// The app's lookup, given once as it starts, before any text of the core's is shown; a second call is ignored.
#[uniffi::export]
pub fn set_text_lookup(lookup: Arc<dyn TextLookup>) {
    if LOOKUP.set(lookup).is_ok() {
        set_translator(Translator { text, plural });
    }
}

fn text(key: &str) -> Option<&'static str> {
    let texts = TEXTS.get_or_init(Mutex::default);
    if let Some(known) = texts.lock().unwrap_or_else(PoisonError::into_inner).get(key) {
        return *known;
    }
    // Asked without the lock held: Swift's lookup may take a moment, and another thread may ask meanwhile.
    let found = LOOKUP.get()?.text(key.to_string()).map(keep);
    texts.lock().unwrap_or_else(PoisonError::into_inner).insert(key.to_string(), found);
    found
}

fn plural(one: &str, count: u64) -> Option<&'static str> {
    LOOKUP.get()?.plural(one.to_string(), count).map(keep)
}

/// `translated`, kept for the rest of the run: the copy kept before when there is one.
fn keep(translated: String) -> &'static str {
    let mut kept = KEPT.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(found) = kept.get(translated.as_str()) {
        return found;
    }
    let leaked: &'static str = Box::leak(translated.into_boxed_str());
    kept.insert(leaked);
    leaked
}

#[cfg(test)]
mod tests {
    use super::*;
    use vox_core::i18n::{tr, tr_in, tr_n};

    /// A table of a text, one in a context and a plural, in Danish, under English no other test asks for (the
    /// translator is the whole test binary's once it is set).
    struct Danish;

    impl TextLookup for Danish {
        fn text(&self, key: String) -> Option<String> {
            match key.as_str() {
                "Only this test" => Some("Kun denne test".into()),
                "test\u{4}Pin" => Some("Fastgør".into()),
                _ => None,
            }
        }

        fn plural(&self, one: String, count: u64) -> Option<String> {
            (one == "{count} test person").then(|| if count == 1 { "{count} testperson" } else { "{count} testpersoner" }.into())
        }
    }

    #[test]
    fn the_core_asks_swift() {
        set_text_lookup(Arc::new(Danish));
        assert_eq!(tr("Only this test"), "Kun denne test");
        assert_eq!(tr("Only this test"), "Kun denne test");
        assert_eq!(tr("Nor this one"), "Nor this one");
        assert_eq!(tr_in("test", "Pin"), "Fastgør");
        assert_eq!(tr_n("{count} test person", "{count} test people", 3), "{count} testpersoner");
        assert_eq!(tr_n("{count} test person", "{count} test people", 1), "{count} testperson");
        assert_eq!(tr_n("{count} test hour", "{count} test hours", 2), "{count} test hours");
        // One copy of a form, however many counts ask for it.
        let four = tr_n("{count} test person", "{count} test people", 4);
        assert!(std::ptr::eq(four, tr_n("{count} test person", "{count} test people", 5)));
    }
}
