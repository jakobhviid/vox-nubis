#!/usr/bin/env python3
"""The docs' references to each other's sections, checked (AGENTS.md, "The green gate").

A reference is a document's name and a section's name in quotes, as the docs and code comments write them:
`(ARCHITECTURE.md, "The store")`. The section is a heading of that document, or a bold run-in label in it
(`- **The timeline:**`), as many sections of SPEC.md and DESIGN.md are; a reference may name the start of one. A
reference to another project's document (`Verso's ARCHITECTURE.md, "..."`) is not checked. Fails, listing each
reference whose section is gone, so a renamed or removed section takes its references with it.
"""
import os
import re
import subprocess
import sys

CHECKED = (".md", ".rs", ".swift", ".py", ".sh", ".toml", ".yml", ".rb")
SKIPPED = ("po/", "third_party/")
REFERENCE = re.compile(r'([A-Za-z0-9_\-/]+\.md)[,:]?\s+(?:section\s+)?"([^"]{2,120})"')
# A comment's or a list's continuation line, joined so a reference wrapped across lines reads as one.
CONTINUATION = re.compile(r"\n[ \t]*(?:///|//!|//|#|\*|--)?[ \t]*")


def anchors(files):
    found = {}
    for path in files:
        if not path.endswith(".md"):
            continue
        names = found.setdefault(os.path.basename(path), set())
        for line in open(path, encoding="utf-8", errors="ignore"):
            heading = re.match(r"^#+\s+(.*?)\s*$", line)
            if heading:
                names.add(heading.group(1))
            for label in re.finditer(r"\*\*([^*]+?)\*\*", line):
                names.add(label.group(1).rstrip(".:"))
    return found


def resolves(section, names):
    return any(name == section or name.startswith(section) or (section.startswith(name) and len(name) > 6)
               for name in names)


def main():
    root = subprocess.run(["git", "rev-parse", "--show-toplevel"], capture_output=True, text=True,
                          check=True).stdout.strip()
    os.chdir(root)
    files = subprocess.run(["git", "ls-files"], capture_output=True, text=True, check=True).stdout.split()
    known = anchors(files)
    total, missing = 0, []
    for path in files:
        if path.startswith(SKIPPED) or not path.endswith(CHECKED):
            continue
        try:
            text = open(path, encoding="utf-8").read()
        except (UnicodeDecodeError, FileNotFoundError):
            continue
        flat = CONTINUATION.sub(" ", text)
        for match in REFERENCE.finditer(flat):
            document = os.path.basename(match.group(1))
            before = flat[max(0, match.start() - 12):match.start()]
            if document not in known or re.search(r"(Verso|Cera)'s\s*$", before):
                continue
            total += 1
            section = re.sub(r"\s+", " ", match.group(2)).strip()
            if not resolves(section, known[document]):
                missing.append(f"{path}: {document}, \"{section}\"")
    for line in sorted(set(missing)):
        print(line, file=sys.stderr)
    print(f"docs: {total} references to sections, {len(set(missing))} to a section that is gone")
    return 1 if missing else 0


if __name__ == "__main__":
    sys.exit(main())
