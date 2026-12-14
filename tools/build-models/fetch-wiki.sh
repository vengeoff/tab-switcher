#!/bin/sh
# Counts words of a Wikipedia dump into <dir>/<code>_wiki.txt (build-models merges it with <code>_full.txt if both exist) (CC BY-SA 4.0), then deletes the dump.
# Usage: fetch-wiki.sh <code> [dir]; e.g. `fetch-wiki.sh be`, `fetch-wiki.sh kk`.
set -eu
code="$1"
dir="${2:-$(dirname "$0")/.cache/corpus}"
bin="${BUILD_MODELS:-cargo run -q --release -p build-models --}"
mkdir -p "$dir"
dump="$dir/${code}wiki-latest-pages-articles.xml.bz2"
[ -s "$dir/${code}_wiki.txt" ] && exit 0
curl -fsSL "${WIKI_MIRROR:-https://dumps.wikimedia.org}/${code}wiki/latest/${code}wiki-latest-pages-articles.xml.bz2" -o "$dump.part"
mv "$dump.part" "$dump"
$bin count-wiki "$code" "$dump" "$dir/${code}_wiki.txt.part"
mv "$dir/${code}_wiki.txt.part" "$dir/${code}_wiki.txt"
rm -f "$dump"
