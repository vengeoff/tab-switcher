#!/bin/sh
# Downloads Tatoeba per-language sentence exports (CC BY 2.0 FR) into target/tatoeba (idempotent).
# Input of `build-models gen-sentences`; only network access of the eval data build.
set -eu
dir="${1:-target/tatoeba}"
mkdir -p "$dir"
for l in eng rus; do
  f="$dir/${l}_sentences.tsv"
  [ -s "$f" ] && continue
  curl -fsSL "https://downloads.tatoeba.org/exports/per_language/$l/${l}_sentences.tsv.bz2" -o "$f.bz2"
  bunzip2 -f "$f.bz2"
done
