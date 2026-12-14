# Attribution

`*.dict.fst` and `*.tri.fst` are derived from word-frequency data:

| Languages | Source | Licence |
|---|---|---|
| en, ru, uk, kk, de, pl | FrequencyWords by Hermit Dave (https://github.com/hermitdave/FrequencyWords, `content/2018/<code>/<code>_full.txt`, pinned in `tools/build-models/fetch.sh`), built from OpenSubtitles data | CC BY-SA 4.0 |
| be, kk (added to the subtitle list) | Wikipedia dumps `bewiki` / `kkwiki` (`*-latest-pages-articles.xml.bz2`, https://dumps.wikimedia.org/), word counts by `build-models count-wiki` | CC BY-SA 4.0 (Wikipedia text) |

Licence text: https://creativecommons.org/licenses/by-sa/4.0/. The derived model files in this
directory are shared under the same licence. Changes: lowercased, filtered to language
letters, most frequent words kept (up to 200 000, fewer where the 2 MB per-language budget
requires), character trigram costs computed. For uk, be, kk, de and pl, counts are
normalized to occurrences per 10^9 corpus tokens; Wikipedia markup is stripped and only
in-alphabet tokens are counted.

Eval sentences (not shipped in the app) come from Tatoeba, CC BY 2.0 FR.
