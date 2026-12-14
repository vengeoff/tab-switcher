use fst::MapBuilder;
use std::collections::BTreeMap;
use std::{env, fs, io::BufWriter, path::Path};
use tabswitcher_core::detect::{
    KEY_FLOOR, KEY_TOP_PREFIX, KEY_TOP_RETRO, KEY_TOP_SHORT, KEY_TOP_TINY, TOP_PREFIX, TOP_RETRO,
    TOP_SHORT, TOP_TINY,
};
use tabswitcher_core::layout::Lang;

mod gen_eval;

const TOP_WORDS: usize = 200_000;
const K: f64 = 0.1;
const MAX_TOTAL_BYTES: u64 = 8 * 1024 * 1024;

/// Shipped languages and their alphabet size plus one for the `$` end marker.
const LANGS: [(Lang, f64); 2] = [(Lang::En, 28.0), (Lang::Ru, 34.0)];

/// Chars allowed in a dictionary word: the alphabet, plus the apostrophe for English.
fn allowed(lang: Lang, c: char) -> bool {
    lang.is_letter(c) || (lang == Lang::En && c == '\'')
}

/// Character trigrams of `^^word$`.
fn trigrams(word: &str) -> Vec<String> {
    let cs: Vec<char> = "^^".chars().chain(word.chars()).chain(['$']).collect();
    cs.windows(3).map(|w| w.iter().collect()).collect()
}

/// Quantized -log10 P(c3|c1c2) with add-k smoothing.
fn cost(tri_weight: f64, ctx_weight: f64, v: f64) -> u64 {
    (-((tri_weight + K) / (ctx_weight + K * v)).log10() * 1000.0).round() as u64
}

/// All words filtered to the language alphabet, by count descending (ties: word bytes ascending).
fn ranked(text: &str, lang: Lang) -> Vec<(String, u64)> {
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for line in text.lines() {
        let Some((w, n)) = line.split_once(' ') else {
            continue;
        };
        let w = w.to_lowercase();
        let (len, Ok(n)) = (w.chars().count(), n.trim().parse::<u64>()) else {
            continue;
        };
        if (1..=24).contains(&len) && w.chars().all(|c| allowed(lang, c)) {
            *counts.entry(w).or_default() += n;
        }
    }
    let mut v: Vec<_> = counts.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v
}

/// Top words by count, sorted by word for the fst builder.
fn parse(text: &str, lang: Lang) -> Vec<(String, u64)> {
    let mut v = ranked(text, lang);
    v.truncate(TOP_WORDS);
    v.sort();
    v
}

fn trigram_model(words: &[(String, u64)], v: f64) -> BTreeMap<String, u64> {
    let mut tri: BTreeMap<String, f64> = BTreeMap::new();
    let mut ctx: BTreeMap<String, f64> = BTreeMap::new();
    for (w, n) in words {
        let weight = (1.0 + *n as f64).ln();
        for t in trigrams(w) {
            let c: String = t.chars().take(2).collect();
            *ctx.entry(c).or_default() += weight;
            *tri.entry(t).or_default() += weight;
        }
    }
    let mut out: BTreeMap<String, u64> = tri
        .iter()
        .map(|(t, w)| {
            let c: String = t.chars().take(2).collect();
            (t.clone(), cost(*w, ctx[&c], v))
        })
        .collect();
    // Unseen trigram: cost in a context of median weight, so it is neither free nor extreme.
    let mut cw: Vec<f64> = ctx.values().copied().collect();
    cw.sort_by(f64::total_cmp);
    out.insert(KEY_FLOOR.into(), cost(0.0, cw[cw.len() / 2], v));
    out
}

/// Counts at ranks TOP_TINY, TOP_SHORT, TOP_PREFIX and TOP_RETRO under their service keys,
/// which sort before every word.
fn thresholds(words: &[(String, u64)]) -> [(String, u64); 4] {
    let mut c: Vec<u64> = words.iter().map(|w| w.1).collect();
    c.sort_unstable_by(|a, b| b.cmp(a));
    [
        (KEY_TOP_TINY.into(), c[TOP_TINY - 1]),
        (KEY_TOP_SHORT.into(), c[TOP_SHORT - 1]),
        (KEY_TOP_PREFIX.into(), c[TOP_PREFIX - 1]),
        (KEY_TOP_RETRO.into(), c[TOP_RETRO - 1]),
    ]
}

fn write_fst<V: Copy + Into<u64>>(path: &Path, map: impl Iterator<Item = (String, V)>) -> u64 {
    let mut b = MapBuilder::new(BufWriter::new(fs::File::create(path).unwrap())).unwrap();
    for (k, v) in map {
        b.insert(k, v.into()).unwrap();
    }
    b.finish().unwrap();
    fs::metadata(path).unwrap().len()
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if let [_, cmd, corpus, assets, out] = &args[..]
        && cmd == "gen-eval"
    {
        return gen_eval::run(corpus, assets, out);
    }
    if let [_, cmd, tatoeba, out] = &args[..]
        && cmd == "gen-sentences"
    {
        return gen_eval::sentences(tatoeba, out);
    }
    let [_, corpus, out] = &args[..] else {
        eprintln!("usage: build-models <corpus> <out-dir>");
        eprintln!("       build-models gen-eval <corpus> <assets> <out.tsv>");
        eprintln!("       build-models gen-sentences <tatoeba-dir> <out-dir>");
        std::process::exit(2);
    };
    fs::create_dir_all(out).unwrap();
    let mut total = 0;
    for (lang, v) in LANGS {
        let code = lang.code();
        let text = fs::read_to_string(Path::new(corpus).join(format!("{code}_full.txt")))
            .unwrap_or_else(|e| panic!("{code}: {e}"));
        let words = parse(&text, lang);
        let dict = Path::new(out).join(format!("{code}.dict.fst"));
        let tri = Path::new(out).join(format!("{code}.tri.fst"));
        let (a, b) = (
            write_fst(
                &dict,
                thresholds(&words).into_iter().chain(words.iter().cloned()),
            ),
            write_fst(&tri, trigram_model(&words, v).into_iter()),
        );
        println!("{code}: {} words, dict {a} B, tri {b} B", words.len());
        total += a + b;
    }
    println!("total {total} B");
    assert!(total <= MAX_TOTAL_BYTES, "models exceed 8 MB");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigrams_of_kot() {
        assert_eq!(trigrams("кот"), ["^^к", "^ко", "кот", "от$"]);
    }

    #[test]
    fn cost_math() {
        // P = 0.1/(0.9+0.1*1) = 0.1 -> 1000
        assert_eq!(cost(0.0, 0.9, 1.0), 1000);
        // P = 1.1/(1+0.1*10) = 0.55 -> 260
        assert_eq!(cost(1.0, 1.0, 10.0), 260);
    }

    #[test]
    fn parse_filters_and_orders() {
        let w = parse("The 5\nthe 3\nb 5\nа1 9\nhello 10\nx\n", Lang::En);
        assert_eq!(
            w,
            [("b".into(), 5), ("hello".into(), 10), ("the".into(), 8)]
        );
    }

    #[test]
    fn model_has_floor_and_sorted_keys() {
        let m = trigram_model(&[("кот".into(), 10)], 34.0);
        assert!(m.contains_key(KEY_FLOOR) && m.contains_key("^^к"));
        assert_eq!(m.keys().next().unwrap(), KEY_FLOOR);
    }
}
