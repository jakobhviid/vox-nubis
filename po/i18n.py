#!/usr/bin/env python3
"""The translations' one tool (ARCHITECTURE.md, "Translations"). The catalogs in this folder are the single source for
every platform: one `<language>.po` per language, made from `vox-nubis.pot`, which this tool extracts from the sources.

    po/i18n.py extract            write vox-nubis.pot from the sources, and bring every .po in line with it (a text
                                  whose English changes only in its mnemonic, `_`, keeps its translation)
    po/i18n.py check              fail when the template is stale, a catalog does not match it or gettext's
                                  `msgfmt --check` refuses it, or a translation drops a placeholder, a plural form or
                                  its mnemonic (the gate runs it); say how many texts wait for a comment for
                                  translators, and how much of each language is translated
    po/i18n.py languages          the languages offered: those with 95% of their texts translated
    po/i18n.py mo DIRECTORY       compile DIRECTORY/<language>/LC_MESSAGES/vox-nubis.mo, for Linux
    po/i18n.py apple DIRECTORY    write the Mac's tables into DIRECTORY, <language>.lproj/VoxNubis.strings,
                                  .stringsdict and InfoPlist.strings, for the languages offered and English (the
                                  Mac's build, mac/build-rust.sh)
    po/i18n.py desktop IN OUT     write the desktop entry IN with its Comment (and the launcher's Keywords) in every
                                  language, as OUT: the launcher entry, and KRunner's runner

The text in English is the key (gettext's msgid) on every platform, with a context where one English text has two
meanings, and `{name}` marks a value filled in at run time. Texts are marked so, with a comment for whoever translates
them where the words alone do not say what they mean and where they show:

    Rust        tr("Sign In"), tr_in("verb", "Pin"), tr_n("{count} person", "{count} people", count), and
                to_translate("...") in a table of texts translated where they show (to_translate_in!("verb", "Pin")
                in a context), each with a `// Translators: ...` comment on the lines just above
    Swift       tr("Sign In", comment: "..."), tr("Pin", context: "verb", comment: "..."),
                tr(one: "{count} person", other: "{count} people", count: count, comment: "..."), and
                LocalizedStringResource("...", table: "VoxNubis", comment: "...") where the system shows the text
                itself (the App Intents a Focus filter is made of)

Python's standard library only, so it runs on the Mac and in every build container as it is. Adapted from Verso's
(THIRD-PARTY-NOTICES.md).
"""

import plistlib
import re
import shutil
import struct
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PO = ROOT / "po"
TEMPLATE = PO / "vox-nubis.pot"
DOMAIN = "vox-nubis"
# The Mac's table, which its tr() will look texts up in (`apple`).
APPLE_TABLE = "VoxNubis"

# The languages, by gettext's code, with Apple's where it differs: Verso's list (ARCHITECTURE.md, "Translations").
# `pt` is Brazilian Portuguese, which both platforms also offer for Portugal; `en` is the source and has no catalog.
LANGUAGES = {
    "da": "da", "de": "de", "es": "es", "fr": "fr", "it": "it", "ja": "ja", "nl": "nl", "pt": "pt", "zh_CN": "zh-Hans",
}
# The languages whose catalog was made by a model and waits for a person who speaks it to read it (ROADMAP.md,
# "Translations"): their header says so.
NEEDS_REVIEW = {"da"}

# Each language's plural rule as gettext writes it, and the forms in its order by CLDR's names, which Apple's
# .stringsdict uses: the rule for whole numbers, which is what Vox Nubis counts.
ONE_OTHER = ("nplurals=2; plural=(n != 1);", ["one", "other"])
ZERO_AND_ONE = ("nplurals=2; plural=(n > 1);", ["one", "other"])
ONLY_OTHER = ("nplurals=1; plural=0;", ["other"])
PLURALS = {
    "en": ONE_OTHER, "da": ONE_OTHER, "de": ONE_OTHER, "es": ONE_OTHER, "fr": ZERO_AND_ONE, "it": ONE_OTHER,
    "ja": ONLY_OTHER, "nl": ONE_OTHER, "pt": ZERO_AND_ONE, "zh_CN": ONLY_OTHER,
}

# A language is offered (as an Apple localization, and in a language setting once there is one) once this share of
# its texts is translated, so nobody chooses a language and meets English on every other screen. Linux's catalogs
# ship in every language they exist in.
OFFERED_SHARE = 0.95

LITERAL = r'"((?:[^"\\]|\\.)*)"'

# Where the marked texts are, read call by call.
CALL_SOURCES = [
    ("linux/**/*.rs", "rust"),
    ("shared/**/*.rs", "rust"),
    ("mac/**/*.swift", "swift"),
]
# Tests, tools, examples and builds hold no texts anyone sees.
SKIPPED = ("/tests/", "Tests/", "/examples/", "/build/", "/target/", "/.build/", "/bin/")

# Each kind of source: the calls that mark a text, and their arguments by name or place.
CALLS = {
    "rust": {"tr": ["text"], "tr_in": ["context", "text"], "tr_n": ["text", "plural"], "to_translate": ["text"],
             "to_translate_in!": ["context", "text"]},
    "swift": {"tr": ["text"], "LocalizedStringResource": ["text"]},
}
# Swift's named arguments, as the catalog names them.
SWIFT_LABELS = {"context": "context", "comment": "comment", "one": "text", "other": "plural"}

# Names, never translated.
UNTRANSLATED = {"Vox Nubis", "Vox Nubis for Nextcloud Talk", "Nextcloud", "Nextcloud Talk", "Talk", "RNNoise"}

# The desktop entries the tarball and the Flatpak carry in every language (`desktop`), each with the fields translated
# and a comment for translators per field: the launcher entry, and KRunner's runner, whose Comment Plasma's search
# settings show.
DESKTOP_ENTRIES = {
    ROOT / "linux/packaging/dev.hviid.VoxNubis.desktop": {
        "Comment": "The app's one-line description in the desktop's list of apps and its search, under the name Vox Nubis.",
        "Keywords": "Words the desktop's app search finds Vox Nubis by. Keep the semicolons: each ends one word or phrase.",
    },
    ROOT / "linux/packaging/dev.hviid.VoxNubis.krunner.desktop": {
        "Comment": "KDE Plasma's search settings: what Vox Nubis's search plugin finds, under its name Vox Nubis.",
    },
}

# The Mac's Info.plist texts macOS shows itself: its questions for the camera, microphone, Focus and local network, and
# the About panel's copyright line (`apple` writes them as InfoPlist.strings).
INFO_PLIST = ROOT / "mac/Config/Info.plist"
INFO_PLIST_COMMENTS = {
    "NSCameraUsageDescription": "macOS's question whether Vox Nubis may use the camera, under the question itself.",
    "NSMicrophoneUsageDescription": "macOS's question whether Vox Nubis may use the microphone, under the question itself.",
    "NSFocusStatusUsageDescription": "macOS's question whether Vox Nubis may know whether a Focus is on.",
    "NSLocalNetworkUsageDescription": "macOS's question whether Vox Nubis may reach the local network.",
    "NSHumanReadableCopyright": "The About panel's line under the version: the non-affiliation notice. Keep the names.",
}

class Entry:
    """A text to translate: its English, its plural in English, its context, the comments for translators, and where
    it is used."""

    def __init__(self, text, plural=None, context=None):
        self.text = text
        self.plural = plural
        self.context = context
        self.comments = []
        self.places = []

    @property
    def key(self):
        return entry_key(self.context, self.text)


def entry_key(context, text):
    return f"{context}\x04{text}" if context else text


def unescape(text):
    """A source literal's value: Rust's line continuation, Unicode escapes (Rust's and Swift's `\\u{201c}`,
    JavaScript's `\\u201c`), and the escapes every one of these languages shares."""
    text = re.sub(r"\\\n\s*", "", text)
    return re.sub(r'\\(u\{[0-9a-fA-F]+\}|u[0-9a-fA-F]{4}|.)', unescape_one, text)


def unescape_one(match):
    escape = match.group(1)
    if escape.startswith("u") and len(escape) > 1:
        return chr(int(escape.strip("u{}"), 16))
    return {"n": "\n", "t": "\t"}.get(escape, escape)


def translators_comment(lines, line_index):
    """The comment for translators just above a line, or at its end: a `Translators:` comment, and the comment lines
    that follow it down to the line."""
    trailing = re.search(r"(?://|#|/\*)\s*Translators:\s*(.*?)\s*(?:\*/)?\s*$", lines[line_index])
    if trailing:
        return trailing.group(1)
    block = []
    index = line_index - 1
    while index >= 0:
        stripped = lines[index].strip()
        if not re.match(r"(//|#(?!\[)|/\*|\*)", stripped):
            break
        block.insert(0, re.sub(r"^(?:///?|#|/\*+|\*+/?)\s?", "", stripped).removesuffix("*/").strip())
        index -= 1
    text = " ".join(part for part in block if part)
    found = text.find("Translators:")
    return text[found + len("Translators:"):].strip() if found >= 0 else None


def string_at(source, index):
    """The string literal starting at `index` (a quote), and the index past it; None when there is no literal."""
    if source.startswith('"""', index):
        return None
    if index >= len(source) or source[index] != '"':
        return None
    position = index + 1
    while position < len(source):
        character = source[position]
        if character == "\\":
            position += 2
            continue
        if character == '"':
            return source[index + 1:position], position + 1
        position += 1
    return None


def call_arguments(source, start):
    """The arguments of the call whose opening parenthesis is at `start`, each as (label, literal or None): the label
    a Swift argument is given, and the string literal raw as written when the argument is one literal alone; None when
    the call does not close."""
    spans = []
    depth = 0
    position = start + 1
    begin = position
    while position < len(source):
        character = source[position]
        if character == '"':
            found = string_at(source, position)
            if not found:
                return None
            position = found[1]
            continue
        if character in "([{":
            depth += 1
        elif character in ")]}":
            if depth == 0:
                spans.append(source[begin:position])
                break
            depth -= 1
        elif character == "," and depth == 0:
            spans.append(source[begin:position])
            begin = position + 1
        position += 1
    else:
        return None
    arguments = []
    for span in spans:
        labelled = re.match(r"\s*([A-Za-z_]\w*)\s*:(?!:)", span)
        label = labelled.group(1) if labelled else None
        rest = span[labelled.end():] if labelled else span
        literal = re.fullmatch(r"\s*" + LITERAL + r"\s*", rest, re.S)
        arguments.append((label, literal.group(1) if literal else None))
    return arguments


def extract_calls(path, kind, found, problems):
    relative = path.relative_to(ROOT)
    source = path.read_text(encoding="utf-8")
    if kind == "rust":
        source = source.split("\n#[cfg(test)]", 1)[0]
    lines = source.split("\n")
    names = "|".join(re.escape(name) for name in CALLS[kind])
    for match in re.finditer(rf"(?<![\w.])({names})\(", source):
        before = source[max(0, match.start() - 8):match.start()]
        if re.search(r"\b(fn|func|def)\s+$", before):
            continue
        line_start = source.rfind("\n", 0, match.start()) + 1
        if re.search(r"(//|^\s*#|^\s*\*)", source[line_start:match.start()]):
            continue
        line = source.count("\n", 0, match.start()) + 1
        arguments = call_arguments(source, match.end() - 1)
        if arguments is None:
            continue
        values = {}
        if kind == "swift":
            for index, (label, literal) in enumerate(arguments):
                name = SWIFT_LABELS.get(label) if label else ("text" if index == 0 else None)
                if name:
                    values[name] = literal
        else:
            for name, (_, literal) in zip(CALLS[kind][match.group(1)], arguments):
                if name:
                    values[name] = literal
        if values.get("text") is None:
            # A variable: the text is marked where it is written (a table, `to_translate`), or it is not a text at all.
            continue
        raw = values["text"]
        if "\\(" in raw or "\\(" in (values.get("plural") or ""):
            problems.append(f"{relative}:{line}: an interpolated text cannot be looked up; use {{name}} placeholders "
                            f"and fill them in: {raw}")
            continue
        text = unescape(raw)
        context = unescape(values["context"]) if values.get("context") else None
        # A name kept in every language is left out, but not the same English in a context of its own (Archive the
        # action, `tr_in("verb", "Archive")`, beside Archive the drive's folder).
        if not re.search(r"[A-Za-z]", text) or text in UNTRANSLATED and not context:
            continue
        comment = unescape(values["comment"]) if values.get("comment") else translators_comment(lines, line - 1)
        add(found, problems, text, unescape(values["plural"]) if values.get("plural") else None, context, comment,
            f"{relative}:{line}")


def add(found, problems, text, plural, context, comment, place):
    key = entry_key(context, text)
    entry = found.get(key)
    if entry is None:
        entry = found[key] = Entry(text, plural, context)
    elif (entry.plural or None) != (plural or None):
        problems.append(f"{place}: {text!r} is used with and without the same plural ({entry.plural!r}, {plural!r}); "
                        f"give one of them a context")
    if comment and comment not in entry.comments:
        entry.comments.append(comment)
    entry.places.append(place)


def skipped(path):
    text = "/" + path.relative_to(ROOT).as_posix()
    return any(part in text for part in SKIPPED)


def extract():
    """Every translatable text, in the order first seen, by key."""
    found = {}
    problems = []
    for pattern, kind in CALL_SOURCES:
        for path in sorted(ROOT.glob(pattern)):
            if not skipped(path):
                extract_calls(path, kind, found, problems)
    for entry, comments in DESKTOP_ENTRIES.items():
        for line in desktop_entry_lines(entry):
            key, _, value = line.partition("=")
            add(found, problems, value, None, None, comments[key], f"{entry.relative_to(ROOT)} ({key})")
    for key, value in info_plist_texts():
        add(found, problems, value, None, None, INFO_PLIST_COMMENTS[key], f"{INFO_PLIST.relative_to(ROOT)} ({key})")
    return found, problems


def info_plist_texts():
    """The Info.plist's texts macOS shows, by their key, in the file's order."""
    with INFO_PLIST.open("rb") as file:
        info = plistlib.load(file)
    return [(key, info[key]) for key in info if key in INFO_PLIST_COMMENTS]


def desktop_entry_fields(path):
    """The fields translated in the desktop entry at `path`: its own, else the launcher entry's."""
    return DESKTOP_ENTRIES.get(Path(path).resolve(), DESKTOP_ENTRIES[ROOT / "linux/packaging/dev.hviid.VoxNubis.desktop"])


def desktop_entry_lines(path):
    fields = desktop_entry_fields(path)
    return [line for line in path.read_text(encoding="utf-8").splitlines() if line.split("=")[0] in fields]


# The catalogs on disk.

def quote(text):
    escaped = text.replace("\\", "\\\\").replace('"', '\\"').replace("\t", "\\t")
    if "\n" not in escaped:
        return '"' + escaped + '"'
    parts = escaped.split("\n")
    lines = [part + "\\n" for part in parts[:-1]] + ([parts[-1]] if parts[-1] else [])
    return '""\n' + "\n".join('"' + line + '"' for line in lines)


def plural_rule(language):
    return PLURALS[language or "en"]


def header(language):
    lines = [
        "Project-Id-Version: vox-nubis",
        "Report-Msgid-Bugs-To: https://github.com/jakobhviid/vox-nubis/issues",
        f"Language: {language}" if language else "Language: ",
        "MIME-Version: 1.0",
        "Content-Type: text/plain; charset=UTF-8",
        "Content-Transfer-Encoding: 8bit",
        f"Plural-Forms: {plural_rule(language)[0]}",
    ]
    return "".join(line + "\n" for line in lines)


def write_catalog(path, entries, translations, language, title):
    """Write a template (no language) or a catalog: the entries in order, each with its translation, the header
    first."""
    forms = len(plural_rule(language)[1]) if language else 2
    out = [f"# {title}", "# This file is part of Vox Nubis, under the MIT license. Made by po/i18n.py."]
    if language in NEEDS_REVIEW:
        out.append("# Needs review: translated by a model following po/glossary.md and po/style/; no person who speaks "
                   "the language has read it yet (ROADMAP.md, \"Translations\").")
    out += ["#", 'msgid ""', "msgstr " + quote(header(language)), ""]
    for entry in entries:
        out += [f"#. {comment}" for comment in entry.comments]
        out += [f"#: {place}" for place in entry.places]
        if entry.context:
            out.append("msgctxt " + quote(entry.context))
        out.append("msgid " + quote(entry.text))
        translated = translations.get(entry.key, [])
        if entry.plural:
            out.append("msgid_plural " + quote(entry.plural))
            out += [f"msgstr[{index}] " + quote(translated[index] if index < len(translated) else "")
                    for index in range(forms)]
        else:
            out.append("msgstr " + quote(translated[0] if translated else ""))
        out.append("")
    path.write_text("\n".join(out), encoding="utf-8")


def read_catalog(path):
    """The translations of a .po file by key, each a list of forms (one, or a plural's), empty when untranslated, the
    header left out; and the entries' plurals by key."""
    translations = {}
    plurals = {}
    current = {}
    field = None

    def flush():
        if current.get("msgid"):
            key = entry_key(current.get("msgctxt"), current["msgid"])
            forms = [current[name] for name in sorted(name for name in current if name.startswith("msgstr"))]
            translations[key] = forms if any(forms) else []
            if "msgid_plural" in current:
                plurals[key] = current["msgid_plural"]

    for line in path.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        keyword = re.match(r"(msgctxt|msgid_plural|msgid|msgstr(?:\[\d+\])?) ", line)
        if keyword:
            name = keyword.group(1)
            # An entry starts at its context, or at its text when it has none.
            if name == "msgctxt" or name == "msgid" and "msgid" in current:
                flush()
                current = {}
            if name.startswith("msgstr["):
                name = f"msgstr[{int(name[7:-1]):03d}]"
            field = name
            current[field] = unescape_po(line[keyword.end():])
        elif line.startswith('"') and field:
            current[field] += unescape_po(line)
        elif not line or line.startswith("#"):
            field = None
    flush()
    return translations, plurals


def unescape_po(quoted):
    inner = quoted.strip()[1:-1]
    return re.sub(r'\\(.)', lambda match: {"n": "\n", "t": "\t"}.get(match.group(1), match.group(1)), inner)


def catalogs():
    return {language: read_catalog(PO / f"{language}.po")[0]
            for language in LANGUAGES if (PO / f"{language}.po").exists()}


def placeholders(text):
    return sorted(re.findall(r"\$?\{[A-Za-z_]+\}", text))


def offered(found, translations):
    """Whether a language is offered: 95% of its texts translated."""
    if not found:
        return False
    done = sum(1 for key in found if translations.get(key))
    return done / len(found) >= OFFERED_SHARE


# The commands.

def command_extract():
    found, problems = extract()
    for problem in problems:
        print(problem, file=sys.stderr)
    write_catalog(TEMPLATE, found.values(), {}, None, "The texts of Vox Nubis to translate.")
    for language in LANGUAGES:
        path = PO / f"{language}.po"
        existing = read_catalog(path)[0] if path.exists() else {}
        dropped = [key for key in existing if key not in found]
        # A text whose English changed only in its mnemonic (the letter after `_`, which a menu underlines) keeps its
        # translation, and the translation its own mnemonic, which goes with its own words.
        renamed = {key.replace("_", ""): key for key in dropped if existing[key]}
        for key in found:
            if not existing.get(key) and key.replace("_", "") in renamed:
                existing[key] = existing[renamed[key.replace("_", "")]]
        write_catalog(path, found.values(), existing, language, f"Vox Nubis in {language}.")
        missing = sum(1 for key in found if not existing.get(key))
        print(f"{language}: {len(found) - missing} of {len(found)} translated, {len(dropped)} dropped")
    return 1 if problems else 0


def command_check():
    found, problems = extract()
    template, template_plurals = read_catalog(TEMPLATE) if TEMPLATE.exists() else ({}, {})
    if set(template) != set(found) or template_plurals != {key: entry.plural for key, entry in found.items()
                                                           if entry.plural}:
        problems.append("po/vox-nubis.pot is out of date: run po/i18n.py extract")
    # gettext's own reading of every catalog: its syntax, its header, and each format and plural it knows.
    msgfmt = shutil.which("msgfmt")
    if msgfmt is None:
        problems.append("msgfmt is not installed (gettext): the catalogs are not checked by gettext")
    for path in [TEMPLATE] + [PO / f"{language}.po" for language in LANGUAGES]:
        if msgfmt and path.exists():
            result = subprocess.run([msgfmt, "--check", "--output-file=/dev/null", str(path)], capture_output=True,
                                    text=True)
            if result.returncode != 0:
                problems.append(f"msgfmt --check {path.relative_to(ROOT)}:\n{result.stderr.strip()}")
    uncommented = sum(1 for entry in found.values() if not entry.comments)
    print(f"{len(found)} texts, {uncommented} without a comment for translators")
    for language, translations in catalogs().items():
        forms = len(plural_rule(language)[1])
        if set(translations) != set(found):
            problems.append(f"po/{language}.po does not match the template: run po/i18n.py extract")
        for key, translated in translations.items():
            entry = found.get(key)
            if not entry or not translated:
                continue
            if entry.plural and (len(translated) != forms or not all(translated)):
                problems.append(f"po/{language}.po: {entry.text!r} needs all {forms} of its plural forms")
            for form in translated:
                if form and placeholders(form) != placeholders(entry.text):
                    problems.append(f"po/{language}.po: the placeholders of {entry.text!r} differ in {form!r}")
                if form and form.endswith("\n") != entry.text.endswith("\n"):
                    problems.append(f"po/{language}.po: {entry.text!r} and its translation end differently")
                if form and "\u2014" in form:
                    problems.append(f"po/{language}.po: {entry.text!r} has an em-dash in {form!r} (AGENTS.md)")
                if form and entry.text.count("_") == 1 and form.count("_") != 1:
                    problems.append(f"po/{language}.po: {entry.text!r} has a mnemonic, and {form!r} needs exactly one")
        done = sum(1 for key in found if translations.get(key))
        print(f"{language}: {done} of {len(found)} translated ({100 * done // max(len(found), 1)}%)")
    for problem in problems:
        print(problem, file=sys.stderr)
    return 1 if problems else 0


def command_languages():
    found, _ = extract()
    for language, translations in sorted(catalogs().items()):
        if offered(found, translations):
            print(language)
    return 0


def command_mo(directory):
    for language, translations in catalogs().items():
        _, plurals = read_catalog(PO / f"{language}.po")
        entries = {}
        for key, translated in translations.items():
            if not translated:
                continue
            original = key + ("\0" + plurals[key] if key in plurals else "")
            entries[original] = "\0".join(translated)
        entries[""] = header(language)
        keys = sorted(entries, key=lambda text: text.encode("utf-8"))
        ids = b""
        strings = b""
        offsets = []
        for key in keys:
            original = key.encode("utf-8")
            translated = entries[key].encode("utf-8")
            offsets.append((len(ids), len(original), len(strings), len(translated)))
            ids += original + b"\0"
            strings += translated + b"\0"
        # The layout of GNU gettext's .mo: a header, the table of originals, the table of translations, the texts.
        start_of_ids = 7 * 4 + 16 * len(keys)
        start_of_strings = start_of_ids + len(ids)
        original_table = b"".join(struct.pack("<II", length, start_of_ids + offset)
                                  for offset, length, _, _ in offsets)
        translation_table = b"".join(struct.pack("<II", length, start_of_strings + offset)
                                     for _, _, offset, length in offsets)
        out = struct.pack("<Iiiiiii", 0x950412DE, 0, len(keys), 7 * 4, 7 * 4 + 8 * len(keys), 0, 0)
        target = Path(directory) / language / "LC_MESSAGES" / f"{DOMAIN}.mo"
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(out + original_table + translation_table + ids + strings)
    return 0


def apple_quote(text):
    escaped = text.replace("\\", "\\\\").replace('"', '\\"').replace("\n", "\\n")
    # Other control characters, as the context's U+0004, as the format's own escape.
    return '"' + re.sub(r"[\x00-\x1f]", lambda match: f"\\U{ord(match.group(0)):04x}", escaped) + '"'


def strings_file(pairs):
    return "/* Made by po/i18n.py from po/. */\n" + "".join(f"{apple_quote(key)} = {apple_quote(value)};\n"
                                                          for key, value in pairs)


def command_apple(directory):
    """The Mac's tables, in DIRECTORY, a folder its app target carries whole as its resources:
    `<language>.lproj/VoxNubis.strings` and `VoxNubis.stringsdict`, every text tr() looks up, by its key (the English,
    or its context and the English joined by U+0004), the plurals in the .stringsdict by CLDR's form names, and `InfoPlist.strings`, the Info.plist's texts macOS shows
    (its questions for the camera and the rest, the About panel's line) by their Info.plist key. An app's
    localizations are its bundle's `.lproj` folders, so only the languages offered get them, and English, which keeps a
    Mac whose first language is English and second one of those in English."""
    found, _ = extract()
    root = Path(directory)
    for language, translations in [("en", {})] + sorted(catalogs().items()):
        if language != "en" and not offered(found, translations):
            continue
        folder = root / f"{LANGUAGES.get(language, language)}.lproj"
        folder.mkdir(parents=True, exist_ok=True)
        singles = [(key, translations[key][0]) for key, entry in found.items()
                   if not entry.plural and translations.get(key)]
        (folder / f"{APPLE_TABLE}.strings").write_text(strings_file(singles), encoding="utf-8")
        names = plural_rule(language if language != "en" else None)[1]
        dictionary = {}
        for key, entry in found.items():
            if entry.plural and translations.get(key):
                variable = {"NSStringFormatSpecTypeKey": "NSStringPluralRuleType", "NSStringFormatValueTypeKey": "d"}
                variable.update(dict(zip(names, translations[key])))
                dictionary[key] = {"NSStringLocalizedFormatKey": "%#@count@", "count": variable}
        (folder / f"{APPLE_TABLE}.stringsdict").write_bytes(stringsdict(dictionary))
        info = [(key, translations[value][0]) for key, value in info_plist_texts() if translations.get(value)]
        (folder / "InfoPlist.strings").write_text(strings_file(info), encoding="utf-8")
    return 0


def stringsdict(dictionary):
    """The plurals' table as an XML property list, which Xcode's build copies (it takes no binary one). A key in a
    context holds U+0004, which plistlib refuses in XML, so it goes in as the character reference `&#4;`, which
    Foundation's reader turns back into U+0004."""
    standin = ""
    keyed = {key.replace("\x04", standin): value for key, value in dictionary.items()}
    return plistlib.dumps(keyed, fmt=plistlib.FMT_XML).replace(standin.encode(), b"&#4;")


def command_desktop(source, target):
    translated = catalogs()
    fields = desktop_entry_fields(source)
    out = []
    for line in Path(source).read_text(encoding="utf-8").splitlines():
        out.append(line)
        key, _, value = line.partition("=")
        if key in fields:
            out += [f"{key}[{language}]={translations[value][0]}"
                    for language, translations in sorted(translated.items()) if translations.get(value)]
    Path(target).parent.mkdir(parents=True, exist_ok=True)
    Path(target).write_text("\n".join(out) + "\n", encoding="utf-8")
    return 0


def main(arguments):
    commands = {"extract": (command_extract, 0), "check": (command_check, 0), "languages": (command_languages, 0),
                "mo": (command_mo, 1), "apple": (command_apple, 1), "desktop": (command_desktop, 2)}
    if not arguments or arguments[0] not in commands or len(arguments) - 1 != commands[arguments[0]][1]:
        print(__doc__, file=sys.stderr)
        return 2
    command, _ = commands[arguments[0]]
    return command(*arguments[1:])


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
