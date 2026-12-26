//! The entries a palette finds (docs/palette.md, section 2, "What goes in"): places, commands and settings, each
//! with a translated title and, if it has one, its shortcut. [`Candidate`] is an entry folded once, to be matched
//! again and again as the person types.

use crate::fold::{fold, Folded};
use std::sync::Arc;

/// An entry's stable id: the app's own scheme, as "conv:<account>:<token>" or "cmd:delete-conversation".
pub type EntryId = String;

/// What an entry is: somewhere to go, a verb, or a setting found by name. Places come first where all else is
/// equal, then commands, then settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Place,
    Command,
    Setting,
}

/// An entry as the app gives it, its texts already translated (the crate holds no catalog).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: EntryId,
    pub kind: Kind,
    /// The title as shown.
    pub title: String,
    /// The title in another language, matched as the title is and never shown: the English one in a translated app.
    pub other_title: Option<String>,
    /// A few real words for the act, translated; matched as word starts only, never shown.
    pub aliases: Vec<String>,
    /// A setting's words, matched as aliases are.
    pub keywords: Vec<String>,
    /// Matched for two words or more, never shown as the title: a conversation's members.
    pub terms: Vec<String>,
    /// The second line: a setting's page, a user id, a server.
    pub detail: Option<String>,
    /// The shortcut, in the app's own notation (a GTK accelerator, a Mac key equivalent).
    pub shortcut: Option<String>,
    /// Asks before it acts: never in what shows before anything is typed.
    pub destructive: bool,
    /// Enter opens a list in the same place (docs/palette.md, rule 2): the row ends in "›", and a screen reader hears
    /// it too. A row that opens a window that asks for more says so with "…" in its title instead.
    pub opens_list: bool,
    /// How many coarse tiers lower it ranks than its match (an archived conversation: 1).
    pub rank_offset: u8,
}

impl Entry {
    pub fn new(id: impl Into<EntryId>, kind: Kind, title: impl Into<String>) -> Self {
        Entry {
            id: id.into(),
            kind,
            title: title.into(),
            other_title: None,
            aliases: Vec::new(),
            keywords: Vec::new(),
            terms: Vec::new(),
            detail: None,
            shortcut: None,
            destructive: false,
            opens_list: false,
            rank_offset: 0,
        }
    }

    /// The other title, left out where it is the title itself.
    pub fn other_title(mut self, other: impl Into<String>) -> Self {
        let other = other.into();
        self.other_title = (other != self.title).then_some(other);
        self
    }

    pub fn aliases<S: Into<String>>(mut self, aliases: impl IntoIterator<Item = S>) -> Self {
        self.aliases = aliases.into_iter().map(Into::into).collect();
        self
    }

    pub fn keywords<S: Into<String>>(mut self, keywords: impl IntoIterator<Item = S>) -> Self {
        self.keywords = keywords.into_iter().map(Into::into).collect();
        self
    }

    pub fn terms<S: Into<String>>(mut self, terms: impl IntoIterator<Item = S>) -> Self {
        self.terms = terms.into_iter().map(Into::into).collect();
        self
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn shortcut(mut self, shortcut: Option<impl Into<String>>) -> Self {
        self.shortcut = shortcut.map(Into::into);
        self
    }

    pub fn destructive(mut self, destructive: bool) -> Self {
        self.destructive = destructive;
        self
    }

    pub fn opens_list(mut self, opens_list: bool) -> Self {
        self.opens_list = opens_list;
        self
    }

    pub fn rank_offset(mut self, offset: u8) -> Self {
        self.rank_offset = offset;
        self
    }
}

/// An entry with its texts folded, made once and matched on every keystroke.
#[derive(Clone, Debug)]
pub struct Candidate {
    pub entry: Arc<Entry>,
    pub(crate) title: Folded,
    pub(crate) other_title: Option<Folded>,
    pub(crate) aliases: Vec<Folded>,
    pub(crate) keywords: Vec<Folded>,
    pub(crate) terms: Vec<Folded>,
}

impl Candidate {
    pub fn new(entry: Entry) -> Self {
        Candidate {
            other_title: entry.other_title.as_deref().map(fold),
            aliases: entry.aliases.iter().map(|alias| fold(alias)).collect(),
            keywords: entry.keywords.iter().map(|keyword| fold(keyword)).collect(),
            terms: entry.terms.iter().map(|term| fold(term)).collect(),
            title: fold(&entry.title),
            entry: Arc::new(entry),
        }
    }

    pub fn id(&self) -> &str {
        &self.entry.id
    }
}

impl From<Entry> for Candidate {
    fn from(entry: Entry) -> Self {
        Candidate::new(entry)
    }
}
