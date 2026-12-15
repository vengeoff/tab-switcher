# Engine eval

Two harnesses measure correction quality:

- `crates/core/tests/eval.rs`: the detector alone, word by word, on `tests/data/eval.tsv`. It asserts precision ≥ 99.5% and recall ≥ 95% for words of 3+ letters, and no early switch on a word that must be kept, without context and with the previous word in the other language.
- `crates/core/tests/eval_engine.rs` (this file): the whole engine, sentence by sentence, key by key. It sees what the word-level eval cannot: short words, the layout carried from word to word, early switches, URLs and code, typos.

```sh
cargo test --release -p tabswitcher-core --test eval_engine -- --nocapture
```

The run prints the table below, `on_key` p99 and Space (word boundary) p99 per scenario, every broken word and the first 20 missed words per scenario.

## Data

| File | Lines | Source |
|---|---|---|
| `sentences-en.txt`, `sentences-ru.txt` | 2 000 each | Tatoeba, CC BY 2.0 FR (`ATTRIBUTION.md`). `tools/build-models/fetch-tatoeba.sh`, then `build-models gen-sentences`: seeded sample of sentences with 3–15 words, every char on a key of that language in the macOS ABC / Russian layouts |
| `mixed.txt` | 187 | Hand-written RU/EN code-switching, each word tagged: `открой/ru PR/en в/ru GitLab/en`. The last 36 lines put a real short word before a word of the other language (`я/ru ем/ru sport/en`, `our/en dj/en сегодня/ru`, `ok/en ;/en привет/ru`): false retro fixes (Task 24) |
| `tokens.txt` | 337 | Hand-written URLs, e-mails, paths, identifiers, versions, hashes, shell and code lines, abbreviations. All typed in the EN layout and must stay as typed |

## Simulator

`Sim` holds the text field (`screen`), the current layout and an `Engine` with `KeyMap::us_russian()`, the embedded models, default settings and the default exception lists. Learning is off, so a result never depends on the order of the data. The app id is fixed, so the per-app prior is neutral.

To type word `w` of language `L`, the user presses `KeyMap::key_for(L, ch)` for each char, whatever the current layout `X`. `Action::None` puts the key's char in `X` on the screen. `Replace` deletes `delete` chars, inserts `insert`, sets the layout to `switch_to` and, with `repost`, adds the key's char in the new layout. Words are separated by a space; the sentence ends with a space so the last word reaches a boundary. Sentence punctuation is part of the Tatoeba text. Each sentence starts in a fresh field (`on_reset`).

## Scenarios

| Scenario | Data | Start layout | User behaviour |
|---|---|---|---|
| `start_right` | sentences + tokens | the sentence language | never switches by hand |
| `start_wrong` | sentences + tokens | the other layout | never switches by hand: what the engine misses stays wrong for the following words too |
| `mixed` | `mixed.txt` | the first word's language | before a word whose language differs from the previous word's, switches by hand with probability 0.7 |
| `typo` | sentences | per sentence, wrong with probability 0.5 | never switches by hand. 3% of words with 3+ letters get one typo: a letter replaced by the letter of an adjacent key in the same row, or dropped. The intended word is the word with the typo |

Random choices use splitmix64 with fixed seeds: every run gives the same counts.

## Metrics

Per intended word, compared with the space-separated word on the final screen:

- `wrong`: typing started in a layout other than the word's language, and the word's keys give different text there (`42`, `-` are never wrong).
- `fixed`: wrong, and the screen shows the intended word. `missed` = wrong − fixed.
- `broken`: not wrong, and the screen shows something else.
- precision = fixed / (fixed + broken), recall = fixed / wrong.
- `chars_late`: keys pressed in the wrong layout, averaged over fixed words (a boundary switch counts the whole word).

Slices: `len1-2` and `len>=3` (letters in a sentence word, 0–2 or 3+), `tokens` (words of `tokens.txt`), `typo` (words with a typo; they also count in their length slice). `ALL` covers every word of the scenario.

## Baseline (Task 18, 2026-12-14, HEAD f7fe441)

Counts are deterministic. Total run time in `--release`: 0.4 s (M1 Pro); about 3.5 s in a debug `cargo test`.

| scenario | slice | words | wrong | fixed | missed | broken | precision | recall | chars_late |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| start_right | ALL | 26 009 | 1 | 0 | 1 | 3 | 0.0000 | 0.0000 | – |
| start_right | len1-2 | 5 811 | 0 | 0 | 0 | 0 | – | – | – |
| start_right | len>=3 | 19 574 | 0 | 0 | 0 | 0 | – | – | – |
| start_right | tokens | 624 | 1 | 0 | 1 | 3 | 0.0000 | 0.0000 | – |
| start_wrong | ALL | 26 009 | 5 374 | 4 197 | 1 177 | 1 | 0.9998 | 0.7810 | 3.61 |
| start_wrong | len1-2 | 5 811 | 1 584 | 709 | 875 | 0 | 1.0000 | 0.4476 | 2.09 |
| start_wrong | len>=3 | 19 574 | 3 428 | 3 285 | 143 | 0 | 1.0000 | 0.9583 | 3.89 |
| start_wrong | tokens | 624 | 362 | 203 | 159 | 1 | 0.9951 | 0.5608 | 4.35 |
| mixed | ALL | 720 | 79 | 66 | 13 | 0 | 1.0000 | 0.8354 | 4.08 |
| mixed | len1-2 | 156 | 18 | 8 | 10 | 0 | 1.0000 | 0.4444 | 2.00 |
| mixed | len>=3 | 564 | 61 | 58 | 3 | 0 | 1.0000 | 0.9508 | 4.36 |
| typo | ALL | 25 385 | 2 571 | 2 058 | 513 | 13 | 0.9937 | 0.8005 | 3.58 |
| typo | len1-2 | 5 811 | 818 | 382 | 436 | 0 | 1.0000 | 0.4670 | 2.08 |
| typo | len>=3 | 19 574 | 1 753 | 1 676 | 77 | 13 | 0.9923 | 0.9561 | 3.93 |
| typo | typo | 574 | 43 | 32 | 11 | 13 | 0.7111 | 0.7442 | 4.50 |

`on_key` p99: 3.6–6.3 µs per scenario (wall clock around each call, release, noisy; not asserted).

Tasks 19–24 asserted bars against this baseline; since the Task 22–24 review the bars are the current table (see Assertions).

What the baseline shows:

- Typed in the right layout, sentences are never broken. Three tokens are: `OAuth2` becomes `Oauth2` (two-capitals fix), `.github/workflows/ci.yml` becomes `юпшерги/workflows/ci.yml` and `["derive"]` becomes `хЭвукшмуЭъ` (boundary switch). The last one leaves the layout in Russian, so the following `}` is typed wrong and missed.
- Short words carry most misses: one-letter words (`I`, `A`, `в`, `и`) are never switched by design, and two-letter words switch only to frequent words. Apostrophe words typed in the Russian layout (`won't` → `цщтэе`, `I'd` → `Шэв`) are missed too.
- A typo in a word typed in the right layout can trigger a switch to junk (`этк` → `'nr`, `Tpm` → `Езь`): 13 broken words, the only precision loss outside tokens.

## After Task 24 and its review fixes

| scenario | slice | words | wrong | fixed | missed | broken | precision | recall | chars_late |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| start_right | ALL | 26 009 | 0 | 0 | 0 | 0 | – | – | – |
| start_right | len1-2 | 5 811 | 0 | 0 | 0 | 0 | – | – | – |
| start_right | len>=3 | 19 574 | 0 | 0 | 0 | 0 | – | – | – |
| start_right | tokens | 624 | 0 | 0 | 0 | 0 | – | – | – |
| start_wrong | ALL | 26 009 | 5 373 | 4 944 | 429 | 0 | 1.0000 | 0.9202 | 3.22 |
| start_wrong | len1-2 | 5 811 | 1 584 | 1 455 | 129 | 0 | 1.0000 | 0.9186 | 1.55 |
| start_wrong | len>=3 | 19 574 | 3 428 | 3 286 | 142 | 0 | 1.0000 | 0.9586 | 3.89 |
| start_wrong | tokens | 624 | 361 | 203 | 158 | 0 | 1.0000 | 0.5623 | 4.35 |
| mixed | ALL | 837 | 91 | 78 | 13 | 0 | 1.0000 | 0.8571 | 4.05 |
| mixed | len1-2 | 188 | 20 | 10 | 10 | 0 | 1.0000 | 0.5000 | 2.00 |
| mixed | len>=3 | 649 | 71 | 68 | 3 | 0 | 1.0000 | 0.9577 | 4.35 |
| typo | ALL | 25 385 | 2 571 | 2 423 | 148 | 13 | 0.9947 | 0.9424 | 3.20 |
| typo | len1-2 | 5 811 | 818 | 747 | 71 | 0 | 1.0000 | 0.9132 | 1.56 |
| typo | len>=3 | 19 574 | 1 753 | 1 676 | 77 | 13 | 0.9923 | 0.9561 | 3.93 |
| typo | typo | 574 | 43 | 32 | 11 | 13 | 0.7111 | 0.7442 | 4.50 |

`on_key` p99: 4.2–4.6 µs per scenario.

Changes since the baseline, per task:

- Task 22 (never-convert tokens): `start_right` `tokens` broken 3 → 0, `start_wrong` `tokens` broken 1 → 0 (precision 0.9951 → 1.0000, recall 0.5608 → 0.5623). Sentence slices unchanged. A key that types a glue char (`@ / \ _ = & # % + * ~ | < > ^ $`) in every active layout starts a token: no switch at it and none until the next Space, Tab or Return, except a switch to Latin (`реезыЖ/` is `https:/` typed in the Russian layout). EN `@ & ^ $` do not glue in EN/RU: they are RU `" . , ;`, which end Russian words typed in the wrong layout. On ABC + Russian (mac) the keys that glue are `/ _ = +`: EN `% *` are RU `: ;`, `~` is RU `[`, `#` is `№`, and `\ | < >` are RU letters (`ё Ё Б Ю`). On ABC + Russian–PC they are `_ = + % * \ |`, and `/` does not glue (it is RU `.`). Accepted cost: Russian text written with a slash or underscore in the wrong layout stays as typed (`lf/ytn` for `да/нет`, `b/bkb` for `и/или`, `rv/x` for `км/ч`, `_ghbdtn_`). Backspace over a glue key ends the token. `code_like` keeps a word with a digit or, in Latin only, a lowercase-uppercase-lowercase run (`getValue`, `iPhone`); Cyrillic camel case is an identifier typed in the wrong layout (`гыуУааусе`). Digits and Latin camel case keep; a dictionary word in brackets or quotes that the other layout reads as letters (`["derive"]`) yields only to a dictionary word; no two-capitals fix with a digit (`OAuth2`).
- Task 23 (previous-word language as a prior): no row changes. The engine keeps the language of the last finished word of 3+ letters in the field (reset clears it, Return keeps it); `MARGIN` shrinks by `CTX_BIAS` = 0.5 for a reading in that language. Lowering alone changes nothing up to 0.7 and wins one `mixed` word at 0.8: in these scenarios the previous word has already switched the layout, so a reading in its language rarely competes. Raising `MARGIN` for a word typed in the previous word's language (as the brief proposed) was tried at 0.05–0.5: it removes 1–5 broken `typo` words but loses 1–2 `mixed` words typed in the previous word's layout (`PDF`, `it's`, `Kubernetes` after a Russian word), below the `mixed` recall bar, so it is not applied. The expected `start_wrong` gain does not appear: its misses come before the first switch, where there is no context or only a short word kept in the wrong layout.
- Task 24 (retro fix of a short word): `start_wrong` `len1-2` recall 0.4476 → 0.9205, `ALL` 0.7811 → 0.9215; `typo` `len1-2` 0.4670 → 0.9156, `ALL` precision 0.9937 → 0.9947; no new broken word anywhere; `mixed` unchanged. When a word switches to `X` (at its boundary or early) and the word before it has at most 3 chars, was kept as typed in the same layout, is followed by exactly one space, reads as one of the top `TOP_RETRO` = 1 000 words of `X`, and its typed form is not a top-1 000 word of its own language, an exception or a learned word, one `Replace` deletes both words and the space and types both in `X` (`z ghbdtn` → `я привет`). The simulator needs no change: `delete` counts the previous word and the space, as the mac layer does. Undo restores both words; learning sees only the switched word. Review fixes: the typed form needs a letter of its own language (`'` → `э`, `;` → `ж` are punctuation), and a typed dictionary word of 2+ letters yields only to a reading `FREQ_RATIO` (1 000) times more frequent, as in `decide_pair` (`ем`/`tv` 22x, `dj`/`во` 22x, `лун`/`key` 160x, `рук`/`her` 270x are kept; 300 is the smallest ratio that keeps them all). Cost: `start_wrong` `len1-2` recall 0.9205 → 0.9186, `typo` `len1-2` 0.9156 → 0.9132. `ye` → `ну` and `YT` → `НЕ` are not retro fixes but the length-2 rule of `decide` (`ну`, `не` typed in EN are common), so they are not in `mixed.txt`. The rank-1 000 count is a new service key (`\u{5}`) in `*.dict.fst`, added to the shipped models from their own word counts (the other three keys recompute to the stored values) and to `build-models`.
- Task 25 (keyboard-aware typo tolerance): `start_wrong` recall `ALL` 0.9202 → 0.9292, `len>=3` 0.9586 → 0.9722, `len1-2` 0.9186 → 0.9208; `typo` `ALL` 0.9424 → 0.9562, `len>=3` 0.9561 → 0.9745, `len1-2` 0.9132 → 0.9175, slice `typo` 0.7442 (32 of 43) → 0.8095 (34 of 42), +6.5 pp; broken unchanged (0, and 13 on `typo`); `mixed` unchanged; word-level recall 0.9797 → 0.9828 at precision 1.0000. (`wrong` shifts a little: a word fixed at its boundary puts the next words of the sentence in the right layout.) When neither reading is a dictionary word and both have 5–16 letters, `Detector::near_count` looks up every form one keyboard typo away: a letter replaced by the letter of a physically adjacent key in that layout (`layout::neighbors`, the ISO letter block by rows, read through the user's `KeyMap`), a letter dropped, a letter doubled (`helo` → `hello`), two neighbours swapped; no arbitrary inserted letter. Apostrophes are ignored in the lookup: the dictionaries store `dont`, `wont`, `were`, not `don't`. A reading found that way scores `dict_score(count) − TYPO_PENALTY` (0.5) if that beats its trigram score, in the typed layout too, so a typo typed right reads as a word and is kept. At most 9 lookups per letter, about 150 at 16; the typed reading is searched only when the other reading would otherwise win. Most of the `start_wrong` gain is not typos but contractions and hyphen words the dictionary stores without the mark (`Tom's`, `We're`, `won't`, `It'll`, `По-моему`, `что-то` typed in the other layout: one edit away from `toms`, `were`, `wont`, `помоему`), and the short words before them that the retro fix now takes along (`I`, `Я`). The `typo` slice is capped by the eval's typo model: half its typos drop a letter, which only an arbitrary insertion would undo, and its remaining misses are shorter than 5 letters or two edits away (`Пллучше-то`). Both readings must be in the length range: with only the reading's own length, `lisy.` (typed right, 4 letters) broke to `дшыню` (5 letters, near a word). `TYPO_PENALTY` from 0 to 0.5 gives the same counts; 0.75 loses a word-level row, 1.0 loses 3 `start_wrong` words. The engine's token check is now O(1) per key (a glue counter next to the per-key flags), no behaviour change.
- Task 26 (context-aware early switch): reverted except `strict` in the review fixes below. no row changes, `chars_late` unchanged (`start_wrong` 3.24); the brief's target of −0.5 chars is not reachable in this eval. When the previous word is in a reading's language (`ctx.prev`), the typed prefix needs a max trigram cost of only `PREFIX_TRI_COST_CTX` = 2 000 instead of 3 000, and only that reading may win; "starts no word" and "the reading starts a top-50 000 word" still hold. `ctx.strict` (Task 27) turns early switching off. The context only differs from the typed layout after a layout change between words that the next word does not follow: in `start_wrong` and `typo` the wrong-layout words come before the first switch (no context, or the context is the typed language), and in `mixed` a word typed in the wrong layout follows a word in that same layout; after a manual switch the next word is in the new layout, which this rule must leave alone, and it does (`mixed` broken stays 0 at every bar tried, 3 000 down to 1 000). The word-level eval now probes early switches twice, without context and with the previous word in the other language: true early switches 791 → 843 rows with context (2 500: 831, 1 500 and 1 000: 849), false ones 0 in both. 2 000 takes most of that and keeps a margin above where it saturates. Budget unchanged: the same prefix walk.
- Task 25–26 review fixes: precision first. (1) A typo candidate counts only if it is one of the top `TOP_SHORT` = 5 000 words of its language, on both readings, and `TYPO_PENALTY` is 2.0. With any dictionary word (subtitle junk, count about 25), right words missing from the dictionary switched: `Шойгу` → `Ijque`, `Ryzen` → `Княут` (`кнут`). Measured on the 168 171 lowercase words of macOS `web2` that are not in the EN dictionary, typed in EN: switches 14 without typo tolerance and 14 now; with the previous word in Russian 19 and 19 (the reviewer counted 0 → 13 and 3 → 43 for Task 25 on its own web2 subset). Top-50 000 as the reviewer proposed left 14 and 41 at penalty 1.0 and 35 and 44 at 0.5; the typed reading also needs the bar, else garbage typed in the wrong layout reads as junk one typo away (`hsdrt`, `;fyreh`) and word-level recall drops to 0.9789. (2) Contractions and hyphen words are looked up exactly with the mark removed (`score_clean`: `we're` → `were`, `что-то` → `чтото`, `won't` → `wont`), at any length; before, only the typo path found them, from 5 letters. This keeps the Task 25 gains and adds more: `start_wrong` `ALL` 0.9292 → 0.9339, `typo` `ALL` 0.9562 → 0.9612, `mixed` `ALL` 0.8571 → 0.8667, `typo` broken 13 → 12 (`I'v` reads as `iv`), slice `typo` unchanged at 0.8095. Word-level recall 0.9828 → 0.9797 (the pre-Task 25 value; the held-out rows the typo path won came from junk neighbours), precision 1.0000. No bar was lowered. (3) The Task 26 lower trigram bar is reverted: it fires only when the layout differs from the previous word's language, that is right after a manual switch or an undo, when the user wants the new layout; it raised false switches on rare words and typos in the reviewer's runs and gained nothing in `eval_engine`. `ctx.strict` still turns early switching off. (4) New `hand` keep rows in `eval.tsv` (and `build-models` `HAND`): names and rare words (`Шойгу`, `Ryzen`, `Пескова`, `Nvidia`, `hexyl`, `lyrate`, `enregister`, `acerb`, ...) and right-layout typos (`cntrolled`, `дучшее`, `фтографий`, `сегодгя`, `thnaks`, ...); the early-switch probe runs over them with and without context, 0 false; a unit test locks a subset.

## After Tasks 25 and 26

| scenario | slice | words | wrong | fixed | missed | broken | precision | recall | chars_late |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| start_right | ALL | 26 009 | 0 | 0 | 0 | 0 | – | – | – |
| start_right | len1-2 | 5 811 | 0 | 0 | 0 | 0 | – | – | – |
| start_right | len>=3 | 19 574 | 0 | 0 | 0 | 0 | – | – | – |
| start_right | tokens | 624 | 0 | 0 | 0 | 0 | – | – | – |
| start_wrong | ALL | 26 009 | 5 324 | 4 947 | 377 | 0 | 1.0000 | 0.9292 | 3.24 |
| start_wrong | len1-2 | 5 811 | 1 578 | 1 453 | 125 | 0 | 1.0000 | 0.9208 | 1.54 |
| start_wrong | len>=3 | 19 574 | 3 385 | 3 291 | 94 | 0 | 1.0000 | 0.9722 | 3.92 |
| start_wrong | tokens | 624 | 361 | 203 | 158 | 0 | 1.0000 | 0.5623 | 4.35 |
| mixed | ALL | 837 | 91 | 78 | 13 | 0 | 1.0000 | 0.8571 | 4.05 |
| mixed | len1-2 | 188 | 20 | 10 | 10 | 0 | 1.0000 | 0.5000 | 2.00 |
| mixed | len>=3 | 649 | 71 | 68 | 3 | 0 | 1.0000 | 0.9577 | 4.35 |
| typo | ALL | 25 385 | 2 537 | 2 426 | 111 | 13 | 0.9947 | 0.9562 | 3.22 |
| typo | len1-2 | 5 811 | 812 | 745 | 67 | 0 | 1.0000 | 0.9175 | 1.56 |
| typo | len>=3 | 19 574 | 1 725 | 1 681 | 44 | 13 | 0.9923 | 0.9745 | 3.96 |
| typo | typo | 574 | 42 | 34 | 8 | 13 | 0.7234 | 0.8095 | 4.56 |

Word-level eval (`eval.rs`): precision 1.0000, recall 0.9797 → 0.9828 (`Ru/held` 0.9257 → 0.9486).

Timing (release, M1 Pro under load average about 10, so noisy; ranges over 3 runs, typo tolerance off → on):

| measure | off | on |
|---|---:|---:|
| `on_key` p99 per scenario (`eval_engine`) | 4.0–4.8 µs | 5.2–6.6 µs |
| Space p99 per scenario, the boundary decision (`eval_engine`) | 3.2–5.1 µs | 10.3–13.5 µs |
| `decide` p99 over 3 178 rows (`eval.rs`) | 4.9–28.8 µs | 33–39 µs |
| callback bench p99 (`session.rs`, 2 004 keys) | 4.4–5.1 µs | 4.2–4.7 µs |

Budget: `decide` p99 ≤ 100 µs, Space p99 ≤ 200 µs, bench p99 within +15% of 4.4 µs. The bench types only dictionary words, so it never searches; in the eval the search moves Space p99 from about 4 to about 11 µs, which lifts `on_key` p99 over all keys by about 15%. No cap was needed beyond the length limits.

## After the Task 25–26 review fixes

| scenario | slice | words | wrong | fixed | missed | broken | precision | recall | chars_late |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| start_right | ALL | 26 009 | 0 | 0 | 0 | 0 | – | – | – |
| start_right | len1-2 | 5 811 | 0 | 0 | 0 | 0 | – | – | – |
| start_right | len>=3 | 19 574 | 0 | 0 | 0 | 0 | – | – | – |
| start_right | tokens | 624 | 0 | 0 | 0 | 0 | – | – | – |
| start_wrong | ALL | 26 009 | 5 297 | 4 947 | 350 | 0 | 1.0000 | 0.9339 | 3.24 |
| start_wrong | len1-2 | 5 811 | 1 575 | 1 455 | 120 | 0 | 1.0000 | 0.9238 | 1.55 |
| start_wrong | len>=3 | 19 574 | 3 361 | 3 289 | 72 | 0 | 1.0000 | 0.9786 | 3.92 |
| start_wrong | tokens | 624 | 361 | 203 | 158 | 0 | 1.0000 | 0.5623 | 4.35 |
| mixed | ALL | 837 | 90 | 78 | 12 | 0 | 1.0000 | 0.8667 | 4.05 |
| mixed | len1-2 | 188 | 20 | 10 | 10 | 0 | 1.0000 | 0.5000 | 2.00 |
| mixed | len>=3 | 649 | 70 | 68 | 2 | 0 | 1.0000 | 0.9714 | 4.35 |
| typo | ALL | 25 385 | 2 523 | 2 425 | 98 | 12 | 0.9951 | 0.9612 | 3.22 |
| typo | len1-2 | 5 811 | 811 | 747 | 64 | 0 | 1.0000 | 0.9211 | 1.56 |
| typo | len>=3 | 19 574 | 1 712 | 1 678 | 34 | 12 | 0.9929 | 0.9801 | 3.96 |
| typo | typo | 574 | 42 | 34 | 8 | 12 | 0.7391 | 0.8095 | 4.56 |

Word-level eval (`eval.rs`, 3 201 rows with the new `hand` rows): precision 1.0000, recall 0.9797; early switches 791 true, 0 false, with and without context.

Timing (release, M1 Pro, load average about 10–14): callback bench p99 4.3–4.4 µs; Space p99 9–13 µs; `on_key` p99 4.9–6.0 µs per scenario; `decide` p99 29–36 µs.

## Current (Task 31B: normalized counts)

Every model, en and ru included, now stores counts per 10^9 corpus tokens (`build-models`, all languages from `Lang::ALL`). The en corpus has 7.35e8 tokens and ru 1.55e8, so en counts scale by 1.36 and ru by 6.46: `FREQ_RATIO` across the pair moves by 4.75x. On raw counts the rule was in effect 210x for a typed Russian word against its English reading and 4 750x the other way; now it is 1 000x both ways. No constant was retuned. `FREQ_RATIO` 500 gives the same word-level recall; 300 wins `ину` back (0.9805) but switches real English words (`celt` → `суде`, `cel` → `суд`), so it stays 1 000.

Over the dictionaries (3+ letters, a typed dictionary word against a dictionary reading), 15 English words now yield to their Russian reading: subtitle junk (`cfl` → `сад`, `ehf` → `ура`, `nen` → `тут`, `vvv` → `ммм`) and `tot` → `еще` (2 000x). 3 Russian words no longer yield to English, among them the `hand` row `ину` → `bye` (326x): it is now missed, and `gen-eval` reports it instead of failing. `eval.tsv` regenerates byte-identical.

| scenario | slice | words | wrong | fixed | missed | broken | precision | recall | chars_late |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| start_wrong | ALL | 26 009 | 5 247 | 4 946 | 301 | 0 | 1.0000 | 0.9426 | 3.24 |
| start_wrong | len1-2 | 5 811 | 1 569 | 1 452 | 117 | 0 | 1.0000 | 0.9254 | 1.54 |
| start_wrong | len>=3 | 19 574 | 3 317 | 3 291 | 26 | 0 | 1.0000 | 0.9922 | 3.92 |
| start_wrong | tokens | 624 | 361 | 203 | 158 | 0 | 1.0000 | 0.5623 | 4.35 |
| mixed | ALL | 837 | 90 | 78 | 12 | 0 | 1.0000 | 0.8667 | 4.05 |
| mixed | len1-2 | 188 | 20 | 10 | 10 | 0 | 1.0000 | 0.5000 | 2.00 |
| mixed | len>=3 | 649 | 70 | 68 | 2 | 0 | 1.0000 | 0.9714 | 4.35 |
| typo | ALL | 25 385 | 2 506 | 2 426 | 80 | 12 | 0.9951 | 0.9681 | 3.22 |
| typo | len1-2 | 5 811 | 808 | 746 | 62 | 0 | 1.0000 | 0.9233 | 1.56 |
| typo | len>=3 | 19 574 | 1 698 | 1 680 | 18 | 12 | 0.9929 | 0.9894 | 3.96 |
| typo | typo | 574 | 42 | 34 | 8 | 12 | 0.7391 | 0.8095 | 4.56 |

`start_right` is unchanged (0 broken). `wrong` falls by 50 on `start_wrong`: fewer words missed at the start of a sentence leave fewer later words in the wrong layout. Hints (off by default) on `start_wrong` drop from 46 (43 right) to 5 (2 right) for the same reason: most missed words they flagged are now typed after a fixed word. Word-level eval: precision 1.0000, recall 0.9797 (`rtu'` → `кегэ` now fixed, `ину` missed); early switches 787 true, 0 false.

## Per pair

`build-models gen-eval <corpus> assets <out.tsv> a:b[:c]` writes `crates/core/tests/data/eval-a-b.tsv` (or `eval-multi-a-b-c.tsv`) over `KeyMap::mac` (layouts dumped from a Mac with `cargo run -p tabswitcher-mac --example dump_layouts`). It samples 1 000 dictionary words (ranks 1–100k) and 500 held-out words (ranks 200k–300k) per language. It adds the default exceptions (en, ru) and 15–20 hand words per language. A word gives a keep row and, per other language, a wrong-layout row labelled with the intended language. The wrong-layout row is skipped when the reading equals the word, or when a letter needs Option. `tests/eval.rs` (`pairs`) counts words of 3+ letters. Early switches are probed on every prefix of 3+ letters, with no previous word and with one: `ok` switches to the intended layout, `bad` to any other layout or on a keep row.

`pair_mode` in detect.rs is set from both tables: `Auto` only at precision >= 0.995 and recall >= 0.95 with two languages and next to each third one, with no bad early switch for the pair alone and at most 0.5% of early switches next to a third (`MULTI_EARLY_BAD`). The test fails otherwise.

Two active languages, measured ungated:

| file | rows | exp_sw | precision | recall | early ok/bad | pair_mode |
|---|---:|---:|---:|---:|---:|---|
| eval.tsv (en/ru) | 3 134 | 1 279 | 1.0000 | 0.9797 | 787/0 | Auto |
| eval-en-uk | 6 351 | 3 014 | 0.9990 | 0.9595 | 3 804/0 | Auto |
| eval-en-be | 6 347 | 3 008 | 1.0000 | 0.9711 | 3 784/0 | Auto |
| eval-en-kk | 6 353 | 3 019 | 0.9990 | 0.6668 | 3 002/0 | ManualOnly |
| eval-en-de | 4 069 | 725 | 0.9960 | 0.6952 | 208/0 | ManualOnly |
| eval-en-pl | 3 336 | 0 | 1.0000 | — | 0/0 | ManualOnly |
| eval-ru-uk | 3 982 | 757 | 0.9980 | 0.6631 | 344/0 | ManualOnly |
| eval-ru-be | 4 718 | 1 420 | 1.0000 | 0.7085 | 758/0 | ManualOnly |
| eval-ru-kk | 4 193 | 986 | 0.8889 | 0.0243 | 52/0 | ManualOnly |
| eval-ru-de | 6 235 | 3 024 | 1.0000 | 0.9821 | 4 454/0 | Auto |
| eval-ru-pl | 5 639 | 2 426 | 0.9996 | 0.9819 | 3 252/0 | Auto |

Three active languages, as the engine runs them: a `ManualOnly` partner's reading competes but never wins, and a row meant for it counts as keep. Each row runs with `Ctx::recent` naming the layout of its language (the user writes in it). The last column runs the same rows with `Ctx::recent` empty (cold start, nothing typed yet) and counts a switch to the right text as a hit: with RU and UK alike the layout is a guess, the text is not. It must stay >= 0.89 (`COLD_RECALL`). With `Ctx::recent` naming the other layout of the script, recall by text is within 0.003 of it (printed, not asserted). Per Auto pair inside the file:

| file | pair | exp_sw | precision | recall | file early ok/bad | recall by text, cold |
|---|---|---:|---:|---:|---:|---:|
| eval-multi-en-ru-uk | en-ru | 3 017 | 0.9986 | 0.9735 | 6 586/2 | 0.9387 |
| | en-uk | 3 015 | 0.9993 | 0.9572 | | 0.9211 |
| eval-multi-en-ru-be | en-ru | 3 017 | 0.9990 | 0.9751 | 7 322/2 | 0.8992 |
| | en-be | 3 016 | 0.9986 | 0.9735 | | 0.9038 |
| eval-multi-en-ru-kk | en-ru | 3 017 | 0.9997 | 0.9741 | 3 639/2 | 0.9741 |
| eval-multi-en-ru-de | en-ru | 3 017 | 0.9983 | 0.9745 | 7 377/0 | 0.9456 |
| | ru-de | 3 025 | 0.9973 | 0.9828 | | 0.9534 |
| eval-multi-en-ru-pl | en-ru | 3 017 | 0.9997 | 0.9745 | 6 559/0 | 0.9748 |
| | ru-pl | 2 369 | 0.9996 | 0.9865 | | 0.9865 |

- en/pl: the Polish Pro base level is the US layout, so no reading differs. Polish letters sit on Option, and there is nothing to detect. The pair is hotkey-only by construction. Option+F types `ń` like Option+N on Polish Pro (checked with `dump_layouts`).
- en/kk: English words typed on the Kazakh layout read as plausible Kazakh. The Kazakh model is built from a small corpus that is full of Russian loanwords. ru/kk: the Russian letters sit on the same keys in both layouts. Only Kazakh-specific letters differ, and they land on the RU digit row.
- en/de: QWERTZ differs from QWERTY only on y/z and punctuation, so few readings differ and most are not words.
- ru/uk and ru/be: most readings differ by one letter (`ы`/`і`), and both are plausible.
- Same text in two layouts (`ghbdtn` reads `привет` in RU and UK) is one candidate in `decide`. Its layout: `ctx.prev`, else the layout of that script typed in last (`Ctx::recent`, kept by the engine), else an Auto partner of the typed layout, else the best score. By score alone RU won 569 of 572 Ukrainian words, and the user was then stuck in a `ManualOnly` pair. A `ManualOnly` layout that reads the same text as an Auto one is no candidate at all: with `Ctx::recent` on KK, en/ru recall in en/ru/kk fell to 0.551 because KK took the word and the engine dropped it. Now it stays 0.974 whatever `Ctx::recent` says. The price: 420 Kazakh words typed in EN get their (right) text in RU, and the layout is left to the hotkey; they are counted neither as hits nor as false switches. Two different texts within `MULTI_MARGIN` (`правилами` in RU, `правіламі` in BE) go to `ctx.prev`, else to the layout in `Ctx::recent`, else keep. Before this, recall of en/ru with a third layout was 0.65–0.83 (review T31B–36).
- `decide_prefix` does not merge: an early switch to a layout with another active layout of the same script (RU next to UK, BE or KK; EN next to DE or PL) waits for the word's end unless `ctx.prev` or `Ctx::recent` names that layout. Only a shared reading (`прив` in RU and UK) left 7/32/7 bad early switches in en/ru/uk, en/ru/be and en/ru/de (160 with no rule); this leaves 2/2/0. With `Ctx::recent` empty it costs 4–9% of early switches; the word boundary fixes those words.
- The engine early-switches next to a `ManualOnly` partner too; only the result is filtered to Auto pairs, as at the word boundary.
- A typed dictionary word whose letters read as punctuation in the other layout is kept: `беру` (`,the`), `бег` (`,tu`), `бюя` (`,.z`), `бук` (`,er`), `жжёшь` (`;;\im`). They are hand keep rows in `eval.tsv`. A non-word keeps switching: `Эцрфе` is `"What`, `хзфслфпуъ` is `[package]`.
- Automatic language choice (macOS and Windows, empty `languages`, `settings::auto_languages`): from the first installed language in `Lang` order, every installed language that is an Auto pair with all chosen so far, so usually en+ru whatever layout is active at launch. `ManualOnly` languages are only added in Settings.
- `decide` p99 after a warm-up pass, every other active language as a candidate, over `eval.tsv`, release build: 26.5 µs (one candidate, `eval`), 27.1 µs (en, ru), 53.2 µs (+uk), 63.0 µs (+de). Both are asserted <= 100 µs; before the warm-up the first rows timed page faults (125.96 µs).

## Assertions

Recall: every `start_wrong`, `mixed` and `typo` row of the current table is a bar, at most 0.005 below it (`BASELINE` in `eval_engine.rs`). Precision as broken counts: 0 on every slice of `start_right`, `start_wrong` and `mixed` (Global Constraints: `broken = 0` on tokens; the Task 18 baseline broke 3), at most `TYPO_BROKEN` = 12 on `typo` (typos in the right layout that switch to junk). A change that raises recall updates `BASELINE` and this table.
