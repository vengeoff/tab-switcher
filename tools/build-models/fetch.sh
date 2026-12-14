#!/bin/sh
# Downloads FrequencyWords corpora (pinned commit) into a cache dir (idempotent, atomic).
# Usage: fetch.sh [dir] [codes...]; default dir tools/build-models/.cache/corpus, codes en ru uk kk de pl.
set -eu
sha=0e18d96445b6cb9a8ca34ab2f88b5056785ac378
dir="${1:-$(dirname "$0")/.cache/corpus}"
[ $# -gt 0 ] && shift
[ $# -gt 0 ] || set -- en ru uk kk de pl
mkdir -p "$dir"
for l in "$@"; do
  [ -s "$dir/${l}_full.txt" ] && continue
  curl -fsSL "https://raw.githubusercontent.com/hermitdave/FrequencyWords/$sha/content/2018/$l/${l}_full.txt" \
    -o "$dir/${l}_full.txt.part"
  mv "$dir/${l}_full.txt.part" "$dir/${l}_full.txt"
done
