#!/bin/sh
# A release's notes: what changed for its users since the previous release, from the commit subjects (AGENTS.md,
# "Versioning"). "New" lists the `feat:` commits and "Fixed" the `fix:` ones; docs, tests, CI and chores are left out.
# Markdown, for the GitHub release; with --platform, one platform's part of them, for the Mac's update window. A
# subject's scope names the platforms it is for (`fix(linux):`, `feat(mac):`); one with no platform in its scope is for
# every platform. Nothing is printed when nothing changed for users.
#
#   ci/release-notes.sh [--platform linux|mac] [PREVIOUS_TAG [END]]
#                                   (since the root commit when no tag is given; up to END, a tag, or HEAD)
set -eu
platform=
if [ "${1:-}" = --platform ]; then
  platform=${2:?--platform needs linux or mac}
  shift 2
fi
range=${1:+$1..}${2:-HEAD}
# The subject without its type, scope and breaking mark, its first letter capitalised unless its first word has a
# capital of its own (iOS, macOS); with a platform, only the subjects for it. Why awk in the C locale: macOS's awk
# stops on a subject that starts with a character beyond ASCII (as "⌘⌫ forgets ...") in a UTF-8 locale, and in C the
# bytes pass as they came (toupper leaves them).
subjects() {
  git log --no-merges --format=%s "$range" |
    LC_ALL=C awk -v type="$1" -v platform="$platform" '
      match($0, "^" type "(\\([^)]*\\))?!?: ") {
        head = substr($0, 1, RLENGTH)
        text = substr($0, RLENGTH + 1)
        scope = ""
        if (match(head, /\([^)]*\)/)) scope = "," substr(head, RSTART + 1, RLENGTH - 2) ","
        gsub(/ /, "", scope)
        # A fix or feature of what users never meet: the release tooling, the docs, the lab, the tests.
        if (scope ~ /,(ci|docs|lab|test|tests),/) next
        if (platform != "" && scope ~ /,(linux|mac),/ && index(scope, "," platform ",") == 0) next
        split(text, words, " ")
        print "- " (substr(words[1], 2) ~ /[A-Z]/ ? text : toupper(substr(text, 1, 1)) substr(text, 2))
      }'
}
new=$(subjects feat)
fixed=$(subjects fix)
if [ -n "$new" ]; then
  printf '### New\n\n%s\n' "$new"
fi
if [ -n "$fixed" ]; then
  [ -n "$new" ] && printf '\n'
  printf '### Fixed\n\n%s\n' "$fixed"
fi
