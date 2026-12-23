# Translating Vox Nubis

How a translation of Vox Nubis is made, by a person or a model (ARCHITECTURE.md, "Translations"). It follows Verso's
way (its `po/style/README.md`), with Vox Nubis's own glossary.

## Making a translation

A text is translated from four things, never from another language's translation, and never from Nextcloud's own
clients' translations (AGENTS.md: they are GPL and AGPL):
1. **The English** (`msgid`, and `msgid_plural` for a count), the source on every platform.
2. **Its comment for translators** (`#.` in the catalog), where it has one: what the text means, where it shows (a
   button, a title, a notification, what a screen reader says) and what each `{name}` holds. A context (`msgctxt`)
   tells two meanings of one English text apart (Talk the verb and Talk the app; Offline the banner and Offline the
   status; Closed a breakout room and Closed a poll).
3. **The glossary** (`../glossary.md`): Vox Nubis's, Talk's and the platforms' terms, in the language's column, and the
   names that stay as they are.
4. **The language's style guide** (`<language>.md`): its voice, its loanwords, its punctuation and the rest. A language
   without one of Vox Nubis's follows Verso's guide for it (`po/style/<language>.md` in Verso), whose rules hold here
   too; Vox Nubis's guide adds only what a chat and call app needs.

The translation goes into `po/<language>.po`; `po/i18n.py check` fails on a placeholder dropped, a plural form
missing or an em-dash, and `msgfmt --check` on a catalog gettext cannot read. An untranslated text shows in English.
A term the glossary lacks and the language needs in several places goes into the glossary first.

**Dates** are a text like the others: GLib's strftime codes (`%e %B %Y`), which a translation reorders and marks as
its language writes a date (Danish `%-d. %B %Y`, where `%-d` is the day without padding). The names of the months and
days come from the system.

## Contributing

A pull request to `po/<language>.po`, with the glossary's column and the style guide where a rule changes. Run
`python3 -I po/i18n.py check` first (it needs gettext's `msgfmt`); a text is never added or changed in the catalog
itself, only in the code, and `po/i18n.py extract` brings the catalogs in line. A new language is added to
`LANGUAGES` and `PLURALS` in `po/i18n.py` first.

## Review

A language translated by a model stays marked as made by a model, in its catalog's header and in ROADMAP.md
("Translations"), until someone who speaks it has read it. A second pass checks every translation against its
comment, the glossary and the style guide: the terms, the placeholders, and the room a button has.
