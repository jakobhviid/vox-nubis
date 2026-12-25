# How Vox Nubis speaks Danish

Verso's Danish guide holds here: its voice ("du", short and plain, no exclamation marks), its loanword rule, its
capitals (sentence case everywhere), its punctuation (“…” quotes, the one-character ellipsis straight after the word,
no dashes for a pause), its verbs (imperatives without an accent: Kopier, Rediger, Annuller), its numbers and its
plurals (`nplurals=2; plural=(n != 1);`). Read it first: `po/style/da.md` in Verso. This guide adds what a chat and
call app needs, and the glossary (`../glossary.md`) has the terms.

**Status:** `po/da.po` is translated in full, made by a model following this guide and the glossary; no Danish speaker
has read it yet (ROADMAP.md, "Translations").

The sources, in order of weight:
- **Apple's Danish**, which most Danes read every day: Beskeder, FaceTime and Telefon on the iPhone and the Mac.
- **GNOME's Danish**, made by the Danish team ([Dansk-gruppen](http://www.dansk-gruppen.dk/)): the `po/da.po` of
  gnome-shell, gnome-control-center, gtk and libadwaita, and of the chat apps Fractal and Polari, on
  [gitlab.gnome.org](https://gitlab.gnome.org).
- **Verso's Danish** (`po/da.po` and `po/style/da.md` in Verso), for the platforms' words and the verbs.

Nextcloud's own Danish is not a source: its clients are GPL and AGPL (AGENTS.md).

## Words

| English | Danish | Why |
|---|---|---|
| message | besked | Apple's Beskeder; GNOME's chat apps say "meddelelse", which reads as a notice |
| conversation | samtale | Everyone; "chat" is kept for the verb ("Chat og ring") |
| call, missed call | opkald, ubesvaret opkald | Apple's Telefon; GNOME Calls' "mistet opkald" reads as lost |
| answer, decline | besvar, afvis | Apple's and GNOME's incoming calls |
| mute, unmute | slå lyden fra, slå lyden til | gnome-shell and gnome-control-center; Fractal's "gør tavs" is for a person |
| thread | tråd | What Danes say about mail and chat |
| mention | omtale, omtalt | Fractal ("Omtale") |
| pin, unpin | fastgør, frigør | gnome-shell ("Frigør"), and Apple's "Fastgør" |
| breakout room | grupperum | Shorter than "breakoutrum", and says what it is |
| guest | gæst | Plain Danish |
| ban | udeluk, udelukket | "Bandlys" is old; "udeluk" says what happens |
| poll, vote | afstemning, stem | Plain Danish |
| tile | felt | A participant's place in a call's grid |
| speaker view | talervisning | The one who speaks, large |
| status: Away | Ikke til stede | Busy is "Optaget", Do Not Disturb "Forstyr ikke" (gnome-shell, Apple) |
| colours | GNOME Settings' accent colours | Blå, Blågrøn, Grøn, Gul, Orange, Rød, Lyserød, Lilla, Skiffergrå |

**A place in the system** takes its platform's own Danish name: GNOME's Settings is Indstillinger and its Apps page
Programmer ("Indstillinger, Programmer"); the top bar is toppanelet, the dash favoritområdet, the app grid
programgitteret; KDE Plasma's system tray is statusområdet and its application launcher programstarteren.
On the Mac, macOS's own Danish: System Settings is Systemindstillinger ("Systemindstillinger, Anonymitet & sikkerhed,
Kamera"), the menu bar menulinjen, the Downloads folder Overførsler. A menu item macOS or Finder has takes their
words (Søg, Find næste, Kvikvis, Åbn med, Søg efter opdateringer…), and a menu bar menu Vox Nubis adds is a noun as
Apple's are (Samtale, Besked, Opkald).

## Sentences

- **A person whose gender a sentence does not know** is "personen" ("personen er udelukket fra denne samtale"), not
  "de", which Danish reads as the plural.
- **Oneself in a list** is "Du" as a subject ("Du og Bob reagerede med 👍") and "dig" after a preposition ("{name}
  (dig)", "inklusive dig"); one's own message's author in the list's preview is "Dig: {text}".
- **A placeholder takes no ending** (Verso's rule): "{name}'s screen" is "Skærm fra {name}", not "{name}s skærm"; Vox
  Nubis's genitive is turned the same way ("ikonet for Vox Nubis").
- **A conversation** is "den", a message "den", a call "det", a poll "den".

## Times and dates

- **A time of day** follows "kl." ("Tilbage kl. {clock}", "{date} kl. {clock}"); the clock itself comes from the
  system, on its 24-hour or 12-hour setting.
- **A date** puts a full stop after the day, and a weekday takes "den": `%-d. %B %Y` (17. november 2026), `%A den %-d.
  %B %Y` (tirsdag den 17. november 2026), `%-d. %B`. `%-d` is the day without padding.
- **"Tomorrow at {time}"** is "I morgen kl. {time}": the clock (9 o'clock) is the system's, as above.

## Plurals

Two forms, as in English. A count shown on a button with the same English in both forms ("{count} more", "All
{count} Replies") still gets both, in case the form differs; in Danish it rarely does ("{count} svar" for both).
