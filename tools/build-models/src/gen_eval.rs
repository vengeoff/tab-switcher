//! `gen-eval`: deterministic eval corpus for `crates/core/tests/eval.rs`.
//!
//! Row: `typed_lang<TAB>typed<TAB>keep|switch<TAB>source`. Every source word gives two rows:
//! typed in its own layout (keep) and typed in the wrong layout via `KeyMap::us_russian()`.
//!
//! Filter rules (none of them looks at the detector):
//! - `dict`: uniform sample of ranks 1..=100k of the model word list (all are dictionary words). No filter.
//! - `held`: uniform sample of ranks 200k..300k of the full alphabet-filtered list, i.e. words the
//!   dictionary does not contain. Dropped when the word is a dictionary word anyway, or when its
//!   wrong-layout reading is a dictionary word of the other language (both readings valid: ambiguous).
//! - Wrong-layout row label: `switch`, except `keep` when the converted text is itself a dictionary
//!   word of the layout it was typed in and the intended word is less than `FREQ_RATIO` times more
//!   frequent (corpus counts). Ground-truth assumption: a reading 1000x rarer (`dct` 12 vs `все`
//!   722 378) is subtitle junk, not what the user meant. Length-2 rows use the same rule; they are
//!   not measured (the detector adds a lower ratio against the top 100 words, see detect.rs).
//! - `default`: every word of `assets/defaults/exceptions-{en,ru}.txt` in its own layout, `keep`.
//! - `hand`: the `HAND` rows below, labelled by intent; `switch` rows must obey the label rule above.
use crate::{SPECS, ranked};
use std::{fmt::Write, fs, path::Path};
use tabswitcher_core::detect::FREQ_RATIO;
use tabswitcher_core::layout::{KeyMap, Lang};

const SEED: u64 = 0x7AB5_1C4E;
const DICT_N: usize = 450;
const HELD_N: usize = 175;
const DICT_RANKS: std::ops::Range<usize> = 0..100_000;
const HELD_RANKS: std::ops::Range<usize> = 200_000..300_000;
const SENTENCES_N: usize = 2_000;
const SENTENCE_WORDS: std::ops::RangeInclusive<usize> = 3..=15;
/// Pool cap: later Tatoeba exports add sentences above it, so the sample stays the same
/// (unless a pooled sentence is edited or deleted).
const MAX_SENTENCE_ID: u64 = 14_000_000;

/// Names, brands, abbreviations, slang, punctuation inside words, mixed case.
const HAND: &[(&str, &str, &str)] = &[
    ("en", "Ivan", "keep"),
    ("en", "Moscow", "keep"),
    ("en", "iPhone", "keep"),
    ("en", "macOS", "keep"),
    ("en", "GitHub", "keep"),
    ("en", "Kubernetes", "keep"),
    ("en", "PostgreSQL", "keep"),
    ("en", "TABswitcher", "keep"),
    ("en", "Xiaomi", "keep"),
    ("en", "Zhukov", "keep"),
    ("en", "NASA", "keep"),
    ("en", "e.g.", "keep"),
    ("en", "i.e.", "keep"),
    ("en", "U.S.", "keep"),
    ("en", "google.com", "keep"),
    ("en", "hello,", "keep"),
    ("en", "ok.", "keep"),
    ("en", "don't", "keep"),
    ("en", "rock'n'roll", "keep"),
    ("en", "well-known", "keep"),
    ("en", "brb", "keep"),
    ("en", "omg", "keep"),
    ("en", "ok", "keep"),
    ("en", "ns", "switch"),
    ("en", "''", "keep"),
    ("en", "\"\"", "keep"),
    ("en", "'''", "keep"),
    ("en", "\"\"\"", "keep"),
    ("en", "\"'", "keep"),
    ("en", "\"{", "keep"),
    ("en", "it.", "keep"),
    ("en", "at.", "keep"),
    ("en", "vs.", "keep"),
    ("en", "hi,", "keep"),
    ("en", "me,", "keep"),
    ("en", "yes.", "keep"),
    ("en", "well,", "keep"),
    ("en", "I,", "keep"),
    ("en", "you;", "keep"),
    ("en", "[link]", "keep"),
    ("en", "main.rs", "keep"),
    ("en", "README.md", "keep"),
    ("en", "a.m.", "keep"),
    ("en", "etc.", "keep"),
    ("en", "Ph.D.", "keep"),
    ("en", "Node.js", "keep"),
    ("en", "Vue.js", "keep"),
    ("en", "next.js", "keep"),
    ("en", "socket.io", "keep"),
    ("en", "github.io", "keep"),
    ("en", "a.k.a.", "keep"),
    ("en", "P.S.", "keep"),
    ("en", "x.com", "keep"),
    ("en", "t.me", "keep"),
    ("en", "St.Petersburg", "keep"),
    ("en", "Ghbdtn", "switch"),
    ("en", "GHBDTN", "switch"),
    ("en", "Vjcrdf", "switch"),
    ("en", "cgfcb,j", "switch"),
    ("en", "gjufkeqcnf", "switch"),
    ("en", "'nj", "switch"),
    ("en", "dct[", "switch"),
    ("en", ";tyf", "switch"),
    ("en", "j,sxyj", "switch"),
    ("en", "nfr", "switch"),
    ("en", "rfr", "switch"),
    ("en", "xnj", "switch"),
    ("en", "Lfdfq", "switch"),
    ("en", "ytn", "switch"),
    ("en", "rjulf", "switch"),
    ("en", "pljhjdj", "switch"),
    ("ru", "Москва", "keep"),
    ("ru", "Яндекс", "keep"),
    ("ru", "Сбербанк", "keep"),
    ("ru", "щас", "keep"),
    ("ru", "чё", "keep"),
    ("ru", "кароч", "keep"),
    ("ru", "ГОСТ", "keep"),
    ("ru", "ООО", "keep"),
    ("ru", "кто-то", "keep"),
    ("ru", "т.е.", "keep"),
    ("ru", "ёжик", "keep"),
    ("ru", "Ёлка", "keep"),
    ("ru", "руддщ", "switch"),
    ("ru", "Руддщ", "switch"),
    ("ru", "цщкдв", "switch"),
    ("ru", "Пщщпду", "switch"),
    ("ru", "зкщоусе", "switch"),
    ("ru", "еуыештп", "switch"),
    ("ru", "рщц", "switch"),
    ("ru", "ершы", "switch"),
    ("ru", "щл", "switch"),
    ("en", "dct", "switch"),
    ("en", "ult", "switch"),
    ("en", "dfc", "switch"),
    ("en", "ktn", "switch"),
    ("en", "ldf", "switch"),
    ("en", "lyz", "switch"),
    ("en", "rtv", "switch"),
    ("en", "ntv", "switch"),
    ("en", "ago", "keep"),
    ("en", "dog", "keep"),
    ("en", "bus", "keep"),
    ("en", "lol", "keep"),
    ("en", "her", "keep"),
    ("en", "here", "keep"),
    ("en", "key", "keep"),
    ("en", "fit", "keep"),
    ("en", "bit", "keep"),
    ("en", "herb", "keep"),
    ("ru", "руку", "keep"),
    ("ru", "рук", "keep"),
    ("ru", "руки", "keep"),
    ("ru", "ешь", "keep"),
    ("ru", "шее", "keep"),
    ("ru", "тут", "keep"),
    ("ru", "ещё", "keep"),
    ("ru", "все", "keep"),
    ("ru", "где", "keep"),
    ("ru", "рун", "switch"),
    ("ru", "ину", "switch"),
    // Task 25 review: words missing from the dictionary (names, rare English) and right-layout
    // typos must stay, at the boundary and early.
    ("ru", "Шойгу", "keep"),
    ("ru", "Пескова", "keep"),
    ("ru", "Хабаровчанка", "keep"),
    ("en", "Ryzen", "keep"),
    ("en", "Nvidia", "keep"),
    ("en", "Zelenskyy", "keep"),
    ("en", "hexyl", "keep"),
    ("en", "lyrate", "keep"),
    ("en", "enregister", "keep"),
    ("en", "abwab", "keep"),
    ("en", "acerb", "keep"),
    ("en", "ceibo", "keep"),
    ("en", "chyle", "keep"),
    ("en", "enzym", "keep"),
    ("en", "fibry", "keep"),
    ("en", "cntrolled", "keep"),
    ("en", "thnaks", "keep"),
    ("en", "becuse", "keep"),
    ("ru", "дучшее", "keep"),
    ("ru", "фтографий", "keep"),
    ("ru", "сегодгя", "keep"),
    ("ru", "спасибл", "keep"),
    ("ru", "хорлшо", "keep"),
];

/// splitmix64: dependency-free and stable across Rust versions.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Indices of `range` in a seeded random order.
fn shuffled(range: std::ops::Range<usize>, state: &mut u64) -> Vec<usize> {
    let mut v: Vec<usize> = range.collect();
    for i in (1..v.len()).rev() {
        v.swap(i, (next(state) % (i as u64 + 1)) as usize);
    }
    v
}

fn lang_of(code: &str) -> Lang {
    Lang::from_code(code).unwrap_or_else(|| panic!("unknown language {code}"))
}

/// The eval pairs EN with RU.
fn other(l: Lang) -> Lang {
    if l == Lang::En { Lang::Ru } else { Lang::En }
}

pub fn run(corpus: &str, assets: &str, out: &str) {
    let km = KeyMap::us_russian();
    let dict = |l: Lang| {
        let p = Path::new(assets).join(format!("models/{}.dict.fst", l.code()));
        fst::Map::new(fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).unwrap()
    };
    let (en_dict, ru_dict) = (dict(Lang::En), dict(Lang::Ru));
    let count = |l: Lang, w: &str| match l {
        Lang::En => en_dict.get(w),
        Lang::Ru => ru_dict.get(w),
    };
    let in_dict = |l: Lang, w: &str| count(l, w).is_some();
    // Wrong-layout `typed` of a word seen `intended` times.
    let label = |l: Lang, typed: &str, intended: u64| match count(l, typed) {
        Some(c) if intended < c.saturating_mul(FREQ_RATIO) => "keep",
        _ => "switch",
    };
    let mut tsv = String::new();
    let mut row = |l: Lang, typed: &str, label: &str, src: &str| {
        writeln!(tsv, "{}\t{typed}\t{label}\t{src}", l.code()).unwrap();
    };
    let mut state = SEED;
    for (l, s) in SPECS.iter().filter_map(|s| Some((s.lang?, s))) {
        let text = fs::read_to_string(Path::new(corpus).join(format!("{}_full.txt", l.code())))
            .unwrap_or_else(|e| panic!("{}: {e}", l.code()));
        let words = ranked(&text, s);
        for (src, ranks, n) in [("dict", DICT_RANKS, DICT_N), ("held", HELD_RANKS, HELD_N)] {
            let picked = shuffled(ranks, &mut state)
                .into_iter()
                .map(|i| (words[i].0.as_str(), words[i].1))
                .filter(|&(w, _)| {
                    src == "dict"
                        || !(in_dict(l, w) || in_dict(other(l), &km.convert(w, l, other(l))))
                })
                .take(n);
            for (w, n) in picked {
                let wrong = km.convert(w, l, other(l));
                row(l, w, "keep", src);
                row(other(l), &wrong, label(other(l), &wrong, n), src);
            }
        }
        let p = Path::new(assets).join(format!("defaults/exceptions-{}.txt", l.code()));
        for w in fs::read_to_string(&p)
            .unwrap()
            .lines()
            .filter(|w| !w.is_empty())
        {
            row(l, w, "keep", "default");
        }
    }
    for &(code, typed, want) in HAND {
        let l = lang_of(code);
        let lower = typed.to_lowercase();
        let intended = count(other(l), &km.convert(&lower, l, other(l))).unwrap_or(0);
        assert!(
            want == "keep" || label(l, &lower, intended) == "switch",
            "{typed}: switch row breaks the label rule"
        );
        row(l, typed, want, "hand");
    }
    fs::write(out, &tsv).unwrap();
    println!("{} rows -> {out}", tsv.lines().count());
}

/// `gen-sentences`: `SENTENCES_N` Tatoeba sentences per language for `crates/core/tests/eval_engine.rs`.
///
/// Pool: id <= `MAX_SENTENCE_ID`, `SENTENCE_WORDS` words separated by single spaces, every char
/// on a key of the language in `KeyMap::us_russian()` (drops `«»`, `—`, curly quotes, other
/// scripts). Seeded shuffle of the pool sorted by id. Line: `id<TAB>sentence`.
pub fn sentences(tatoeba: &str, out: &str) {
    let km = KeyMap::us_russian();
    let mut state = SEED;
    for (code, file) in [("en", "eng"), ("ru", "rus")] {
        let l = lang_of(code);
        let p = Path::new(tatoeba).join(format!("{file}_sentences.tsv"));
        let text = fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
        let mut pool: Vec<(u64, &str)> = text
            .lines()
            .filter_map(|line| {
                let mut f = line.splitn(3, '\t');
                let (id, _, s) = (f.next()?.parse().ok()?, f.next()?, f.next()?);
                let words = s.split(' ');
                (id <= MAX_SENTENCE_ID
                    && SENTENCE_WORDS.contains(&words.clone().count())
                    && words.clone().all(|w| !w.is_empty())
                    && s.chars().all(|c| c == ' ' || km.key_for(l, c).is_some()))
                .then_some((id, s))
            })
            .collect();
        pool.sort_unstable();
        let mut lines = String::new();
        for i in shuffled(0..pool.len(), &mut state)
            .into_iter()
            .take(SENTENCES_N)
        {
            writeln!(lines, "{}\t{}", pool[i].0, pool[i].1).unwrap();
        }
        let p = Path::new(out).join(format!("sentences-{code}.txt"));
        fs::write(&p, lines).unwrap();
        println!(
            "{code}: {SENTENCES_N} of {} pooled -> {}",
            pool.len(),
            p.display()
        );
    }
}
