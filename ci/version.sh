#!/bin/sh
# The version (AGENTS.md, "Versioning"): the release a build is a candidate for, with no channel in it. Counted from the
# last stable release's tag, the newest `vX.Y.Z` tag reachable from HEAD (`v0.4.2`), with one bump for the commits since
# it, by the largest their subjects ask for: a breaking `type!:` the major, a `feat:` the minor, anything else the
# patch. A beta published since that release (`v1.0.0-beta.1`, reachable from HEAD) is the least it takes, so a version
# the maintainer chose for a beta (`ci/release.sh build --version`) holds for the builds after it. At a stable tag it is
# the tag's own version. `ci/release.sh build` numbers its files from here, so they, the About window and `--version`
# agree; the build number beside it (the build's UTC time) tells two builds of one version apart.
#
# While the major version is 0, as until the public launch, a breaking change bumps the minor, as semantic versioning
# has it for 0.x. A checkout without the tags (a shallow clone) has nothing to count from, and stops.
#
#   ci/version.sh            print the version, such as 0.4.0
#   ci/version.sh --stamp    also write it into Cargo.toml, for a build that reads it there
set -eu
cd "$(dirname "$0")/.."

# Whether version $1 is above $2, by their numbers.
above() {
  [ "$1" != "$2" ] && [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | tail -n 1)" = "$1" ]
}

version=""
since=""
if last=$(git describe --tags --abbrev=0 --match 'v[0-9]*' --exclude 'v*-*' HEAD 2>/dev/null); then
  tagged=${last#v}
  echo "$tagged" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$' ||
    { echo "ci/version.sh: the tag $last is not a version (vMAJOR.MINOR.PATCH)" >&2; exit 1; }
  since=$last
  if [ "$(git rev-list --count "$last..HEAD")" -eq 0 ]; then
    version=$tagged
  else
    subjects=$(git log --format=%s "$last..HEAD")
    if printf '%s\n' "$subjects" | grep -Eq '^[A-Za-z]+(\([^)]*\))?!:'; then
      bump=major
      [ "${tagged%%.*}" = 0 ] && bump=minor
    elif printf '%s\n' "$subjects" | grep -Eq '^feat(\([^)]*\))?:'; then
      bump=minor
    else
      bump=patch
    fi
    version=$(echo "$tagged" | awk -F. -v bump="$bump" '{
      if (bump == "major") print ($1 + 1) ".0.0"
      else if (bump == "minor") print $1 "." ($2 + 1) ".0"
      else print $1 "." $2 "." ($3 + 1)
    }')
  fi
fi

# The betas since the last stable release (all of them before the first), reachable from HEAD: the newest's version is
# the least this one takes. A stable tag on HEAD itself has none after it.
for beta in $(git tag --merged HEAD ${since:+--no-merged "$since"} --list 'v[0-9]*-*'); do
  bare=${beta#v}
  bare=${bare%%-*}
  echo "$bare" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$' || continue
  if [ -z "$version" ] || above "$bare" "$version"; then
    version=$bare
  fi
done

[ -n "$version" ] || { echo "ci/version.sh: no v tag in this checkout's history; fetch the tags (git fetch --tags)" >&2; exit 1; }

if [ "${1:-}" = --stamp ]; then
  stamped=$(mktemp)
  sed -E "s/^version = \"[^\"]*\"/version = \"$version\"/" Cargo.toml > "$stamped" && mv "$stamped" Cargo.toml
fi
echo "$version"
