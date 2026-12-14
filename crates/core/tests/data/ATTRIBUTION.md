# Test data attribution

## `sentences-en.txt`, `sentences-ru.txt`

Sentences from [Tatoeba](https://tatoeba.org), licensed under
[CC BY 2.0 FR](https://creativecommons.org/licenses/by/2.0/fr/). Each line starts with the
Tatoeba sentence id; the author and history of a sentence are at
`https://tatoeba.org/sentences/show/<id>`. Sentences are unchanged, only selected.

Source: per-language exports `eng_sentences.tsv.bz2` and `rus_sentences.tsv.bz2` from
`https://downloads.tatoeba.org/exports/per_language/`, export of 2026-12-12. Rebuild:

```sh
tools/build-models/fetch-tatoeba.sh target/tatoeba
cargo run --release -p build-models -- gen-sentences target/tatoeba crates/core/tests/data
```

The selection is deterministic (seeded shuffle of sentences with id <= 14 000 000), so a newer
export gives the same files unless one of the chosen sentences was edited or deleted.

## `mixed.txt`, `tokens.txt`

Written by hand for this project; same license as the code (MIT). Product and service names
appear only as words people type.
