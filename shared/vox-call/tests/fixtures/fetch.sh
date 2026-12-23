#!/usr/bin/env bash
# Fetches the audio measurement's sources (sources.tsv) into cache/, each checked against its sha256. A file already
# there and matching is kept. Needs curl and sha256sum.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$here/cache"
status=0
while IFS=$'\t' read -r name url bytes sha256 _; do
    [[ -z $name || $name == \#* ]] && continue
    target="$here/cache/$name.ogg"
    if [[ -f $target ]] && echo "$sha256  $target" | sha256sum --check --status; then
        continue
    fi
    range=()
    [[ $bytes != all ]] && range=(--range "0-$((bytes - 1))")
    curl --fail --silent --show-error --location --user-agent "vox-nubis-audio-fixtures" "${range[@]}" --output "$target.part" "$url"
    if echo "$sha256  $target.part" | sha256sum --check --status; then
        mv "$target.part" "$target"
        echo "fetched $name"
    else
        echo "$name: the checksum does not match ($url)" >&2
        rm -f "$target.part"
        status=1
    fi
done <"$here/sources.tsv"
exit $status
