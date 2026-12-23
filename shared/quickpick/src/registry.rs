//! The command registry (docs/palette.md, "What goes in" and "Aliases"): commands with their "applies when" as a
//! predicate over the app's own context, so the list holds only what applies now (hidden, never dimmed).
//!
//! The alias rules are checked here ([`Registry::check`]), for every app: at most three aliases per entry, none
//! shorter than three letters, and none equal to another entry's title or alias, folded. Commands that are each other's
//! alternatives (Mute and Unmute, of which only the one that differs shows) share an `exclusive` group and may share
//! aliases.

use crate::entry::Entry;
use crate::fold::fold;
use std::collections::HashMap;

/// At most this many aliases per entry.
pub const MAX_ALIASES: usize = 3;
/// An alias has at least this many letters.
pub const MIN_ALIAS_LETTERS: usize = 3;

/// A command: its entry, and when it applies.
pub struct Command<C> {
    pub entry: Entry,
    pub applies: fn(&C) -> bool,
    /// Commands of which only one applies at a time share a group, and may share aliases.
    pub exclusive: Option<&'static str>,
}

/// The commands, in the app's order.
pub struct Registry<C> {
    commands: Vec<Command<C>>,
}

impl<C> Registry<C> {
    pub fn new(commands: Vec<Command<C>>) -> Self {
        Registry { commands }
    }

    /// The commands that apply in `context`, in the registry's order.
    pub fn applicable<'a>(&'a self, context: &'a C) -> impl Iterator<Item = &'a Entry> + 'a {
        self.commands.iter().filter(move |command| (command.applies)(context)).map(|command| &command.entry)
    }

    pub fn get(&self, id: &str) -> Option<&Command<C>> {
        self.commands.iter().find(|command| command.entry.id == id)
    }

    pub fn all(&self) -> impl Iterator<Item = &Command<C>> {
        self.commands.iter()
    }

    /// The broken alias rules, each said in a line; empty when all hold. `others` are entries shown beside the
    /// commands (settings), whose titles and keywords an alias must not equal either.
    pub fn check(&self, others: &[Entry]) -> Vec<String> {
        let mut broken = Vec::new();
        // Every title and alias, folded, with whose it is.
        let mut names: HashMap<String, Vec<(&str, Option<&str>)>> = HashMap::new();
        let commands = self.commands.iter().map(|command| (&command.entry, command.exclusive));
        let others = others.iter().map(|entry| (entry, None));
        for (entry, exclusive) in commands.clone().chain(others.clone()) {
            for name in std::iter::once(&entry.title).chain(&entry.aliases).chain(&entry.keywords) {
                let folded: String = fold(name).normal().into_iter().collect();
                let owners = names.entry(folded).or_default();
                if !owners.iter().any(|(id, _)| *id == entry.id) {
                    owners.push((&entry.id, exclusive));
                }
            }
        }
        for (entry, _) in commands {
            if entry.aliases.len() > MAX_ALIASES {
                broken.push(format!("{} has {} aliases, more than {MAX_ALIASES}", entry.id, entry.aliases.len()));
            }
            for alias in &entry.aliases {
                let letters = fold(alias).chars().iter().filter(|character| character.is_alphanumeric()).count();
                if letters < MIN_ALIAS_LETTERS {
                    broken.push(format!("{}'s alias \"{alias}\" is shorter than {MIN_ALIAS_LETTERS} letters", entry.id));
                }
            }
        }
        let mut clashes: Vec<String> = names
            .iter()
            .filter(|(_, owners)| owners.len() > 1)
            .filter(|(_, owners)| {
                let group = owners[0].1;
                group.is_none() || owners.iter().any(|(_, other)| *other != group)
            })
            .map(|(name, owners)| format!("\"{name}\" names {}", owners.iter().map(|(id, _)| *id).collect::<Vec<_>>().join(" and ")))
            .collect();
        clashes.sort();
        broken.extend(clashes);
        broken
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entry::Kind;

    struct Context {
        in_call: bool,
        muted: bool,
    }

    fn registry() -> Registry<Context> {
        Registry::new(vec![
            Command { entry: Entry::new("cmd:mute", Kind::Command, "Mute").aliases(["silence"]), applies: |context| context.in_call && !context.muted, exclusive: Some("mute") },
            Command { entry: Entry::new("cmd:unmute", Kind::Command, "Unmute").aliases(["silence"]), applies: |context| context.in_call && context.muted, exclusive: Some("mute") },
            Command { entry: Entry::new("cmd:new", Kind::Command, "New Conversation…").aliases(["chat", "message"]), applies: |_| true, exclusive: None },
        ])
    }

    #[test]
    fn only_what_applies_now() {
        let registry = registry();
        let titles = |context: Context| registry.applicable(&context).map(|entry| entry.title.clone()).collect::<Vec<_>>();
        assert_eq!(titles(Context { in_call: false, muted: false }), ["New Conversation…"]);
        assert_eq!(titles(Context { in_call: true, muted: true }), ["Unmute", "New Conversation…"]);
        assert!(registry.get("cmd:mute").is_some());
    }

    #[test]
    fn the_alias_rules() {
        let registry = registry();
        assert!(registry.check(&[]).is_empty(), "alternatives may share aliases: {:?}", registry.check(&[]));
        let setting = Entry::new("set:chat", Kind::Setting, "Chat");
        assert_eq!(registry.check(&[setting]), ["\"chat\" names cmd:new and set:chat"]);
        let bad = Registry::<Context>::new(vec![
            Command { entry: Entry::new("cmd:a", Kind::Command, "Archive").aliases(["ok", "one", "two", "three"]), applies: |_| true, exclusive: None },
            Command { entry: Entry::new("cmd:b", Kind::Command, "Ärchive"), applies: |_| true, exclusive: None },
        ]);
        assert_eq!(
            bad.check(&[]),
            ["cmd:a has 4 aliases, more than 3", "cmd:a's alias \"ok\" is shorter than 3 letters", "\"archive\" names cmd:a and cmd:b"]
        );
    }
}
