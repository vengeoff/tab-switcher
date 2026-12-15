use fst::MapBuilder;
use std::collections::{BTreeMap, HashMap};
use std::{env, fs, io::BufWriter, path::Path};
use tabswitcher_core::detect::{
    KEY_FLOOR, KEY_TOP_PREFIX, KEY_TOP_RETRO, KEY_TOP_SHORT, KEY_TOP_TINY, TOP_PREFIX, TOP_RETRO,
    TOP_SHORT, TOP_TINY,
};
use tabswitcher_core::layout::Lang;

mod gen_eval;

const K: f64 = 0.1;
const MAX_LANG_BYTES: u64 = 2 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 20 * 1024 * 1024;
/// Normalized counts are per this many corpus tokens, so corpora of different size compare.
const PER: f64 = 1e9;

/// A model to build. `lang` is set for the shipped en/ru pair (alphabet from the core);
/// the rest carry their own alphabet. `norm` rescales counts to per-10^9 tokens (en/ru stay raw
/// so their models stay byte-identical until phase B). `v` is the alphabet size plus one for `$`.
struct Spec {
    code: &'static str,
    lang: Option<Lang>,
    alpha: &'static str,
    v: f64,
    norm: bool,
    top: usize,
}

// ponytail: phase B replaces this table with `Lang::ALL` and `Lang::is_letter`, drops `alpha`.
const SPECS: [Spec; 7] = [
    spec("en", Some(Lang::En), "", 28.0, false, 200_000),
    spec("ru", Some(Lang::Ru), "", 34.0, false, 200_000),
    spec(
        "uk",
        None,
        "абвгдежзийклмнопрстуфхцчшщьюяєіїґ'",
        35.0,
        true,
        200_000,
    ),
    spec(
        "be",
        None,
        "абвгдеёжзійклмнопрстуўфхцчшыьэюя'",
        34.0,
        true,
        200_000,
    ),
    spec(
        "kk",
        None,
        "абвгдеёжзийклмнопрстуфхцчшщъыьэюяәғқңөұүһі",
        43.0,
        true,
        150_000,
    ),
    spec(
        "de",
        None,
        "abcdefghijklmnopqrstuvwxyzäöüß",
        31.0,
        true,
        200_000,
    ),
    spec(
        "pl",
        None,
        "abcdefghijklmnopqrstuvwxyząćęłńóśźż",
        36.0,
        true,
        200_000,
    ),
];

const fn spec(
    code: &'static str,
    lang: Option<Lang>,
    alpha: &'static str,
    v: f64,
    norm: bool,
    top: usize,
) -> Spec {
    Spec {
        code,
        lang,
        alpha,
        v,
        norm,
        top,
    }
}

/// Chars allowed in a dictionary word: the alphabet, plus the apostrophe for English.
fn allowed(s: &Spec, c: char) -> bool {
    match s.lang {
        Some(l) => l.is_letter(c) || (l == Lang::En && c == '\''),
        None => s.alpha.contains(c),
    }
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
fn ranked(text: &str, s: &Spec) -> Vec<(String, u64)> {
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    for line in text.lines() {
        let Some((w, n)) = line.split_once(' ') else {
            continue;
        };
        let w = w.to_lowercase();
        let (len, Ok(n)) = (w.chars().count(), n.trim().parse::<u64>()) else {
            continue;
        };
        if (1..=24).contains(&len) && w.chars().all(|c| allowed(s, c)) {
            *counts.entry(w).or_default() += n;
        }
    }
    if s.norm {
        let total: u64 = text
            .lines()
            .filter_map(|l| l.rsplit_once(' ')?.1.trim().parse::<u64>().ok())
            .sum();
        for n in counts.values_mut() {
            *n = ((*n as f64 * PER / total as f64).round() as u64).max(1);
        }
    }
    let mut v: Vec<_> = counts.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    v
}

/// Top words by count, sorted by word for the fst builder.
fn parse(text: &str, s: &Spec) -> Vec<(String, u64)> {
    let mut v = ranked(text, s);
    v.truncate(s.top);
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
    // A list shorter than the rank: every word is inside that top, so the bar is the lowest count.
    let at = |rank: usize| c.get(rank - 1).or(c.last()).copied().unwrap_or(0);
    [
        (KEY_TOP_TINY.into(), at(TOP_TINY)),
        (KEY_TOP_SHORT.into(), at(TOP_SHORT)),
        (KEY_TOP_PREFIX.into(), at(TOP_PREFIX)),
        (KEY_TOP_RETRO.into(), at(TOP_RETRO)),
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

/// Text of a wiki page line with markup dropped: `{{templates}}` (depth carried across lines),
/// `<tags>`, `[[File:..]]`-style links, and `[[a|b]]` reduced to `b`.
/// ponytail: no real wikitext parser; unbalanced markup leaks a few junk tokens, which the
/// alphabet filter and the top-N cut absorb.
fn strip_markup(line: &str, depth: &mut u32) -> String {
    let cs: Vec<char> = line.chars().collect();
    let (mut out, mut i) = (String::new(), 0);
    while i < cs.len() {
        let at = |s: &str| cs[i..].iter().take(2).collect::<String>() == s;
        if at("{{") {
            *depth += 1;
            i += 2;
        } else if at("}}") {
            *depth = depth.saturating_sub(1);
            i += 2;
        } else if *depth > 0 {
            i += 1;
        } else if at("[[") {
            let end = (i..cs.len()).find(|&j| cs[j..].iter().take(2).collect::<String>() == "]]");
            let inner: String = cs[i + 2..end.unwrap_or(cs.len())].iter().collect();
            if !inner.contains(':') {
                out.push_str(inner.rsplit('|').next().unwrap_or(""));
            }
            i = end.map_or(cs.len(), |e| e + 2);
        } else if cs[i] == '<' {
            while i < cs.len() && cs[i] != '>' {
                i += 1;
            }
            i += 1;
            out.push(' ');
        } else {
            out.push(cs[i]);
            i += 1;
        }
    }
    out
}

/// Streams a `*-pages-articles.xml.bz2` dump, counts in-alphabet tokens, writes `word count`
/// lines (count >= 2, descending) in the FrequencyWords format.
fn count_wiki(code: &str, dump: &str, out: &str) {
    use std::io::{BufRead, BufReader, Write};
    let s = SPECS.iter().find(|s| s.code == code).expect("unknown code");
    let rd = BufReader::new(bzip2::read::MultiBzDecoder::new(
        fs::File::open(dump).unwrap(),
    ));
    let mut counts: HashMap<String, u64> = HashMap::new();
    let (mut in_text, mut depth) = (false, 0);
    for line in rd.lines() {
        // A truncated dump (partial download) ends the count early: a prefix of pages is enough.
        let Ok(line) = line else { break };
        let mut body = line.as_str();
        if let Some(p) = body.find("<text") {
            in_text = true;
            depth = 0;
            body = &body[p..];
            body = body.split_once('>').map_or("", |x| x.1);
        }
        if !in_text {
            continue;
        }
        let end = body.find("</text>");
        let body = &body[..end.unwrap_or(body.len())];
        in_text = end.is_none();
        // Table rows and headers carry markup, not prose.
        if body.starts_with(['|', '!', '{']) && depth == 0 && !body.starts_with("{{") {
            continue;
        }
        let text = strip_markup(body, &mut depth)
            .to_lowercase()
            .replace('’', "'");
        for w in text.split(|c: char| !(c.is_alphabetic() || c == '\'')) {
            let w = w.trim_matches('\'');
            if !w.is_empty() && w.chars().all(|c| allowed(s, c)) {
                *counts.entry(w.to_string()).or_default() += 1;
            }
        }
    }
    let mut v: Vec<_> = counts.into_iter().filter(|(_, n)| *n >= 2).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut f = BufWriter::new(fs::File::create(out).unwrap());
    for (w, n) in &v {
        writeln!(f, "{w} {n}").unwrap();
    }
    f.flush().unwrap();
    println!("{code}: {} distinct words", v.len());
}

/// Candidates for `impossible` in crates/core/src/detect.rs: letters that start, and letter
/// pairs inside, at most `RARE` of the model's word tokens (subtitle junk makes "never" useless:
/// every letter starts some top-200k word). Picked by hand, checked by eval.
fn impossible(code: &str, model: &str) {
    use fst::Streamer;
    const RARE: f64 = 1e-6;
    let lang = Lang::from_code(code).expect("unknown code");
    let map = fst::Map::new(fs::read(model).unwrap()).unwrap();
    let alpha: Vec<char> = (0..0x500u32)
        .filter_map(char::from_u32)
        .filter(|&c| lang.is_letter(c))
        .collect();
    let (mut first, mut pairs) = (HashMap::new(), HashMap::new());
    let mut total = 0.0;
    let mut s = map.stream();
    while let Some((w, n)) = s.next() {
        let w: Vec<char> = String::from_utf8_lossy(w).chars().collect();
        let Some(&c) = w.first().filter(|c| lang.is_letter(**c)) else {
            continue;
        };
        total += n as f64;
        *first.entry(c).or_insert(0.0) += n as f64;
        for p in w.windows(2) {
            *pairs.entry((p[0], p[1])).or_insert(0.0) += n as f64;
        }
    }
    let rare = |n: Option<&f64>| n.copied().unwrap_or(0.0) / total <= RARE;
    let mut starts: Vec<(f64, char)> = alpha
        .iter()
        .map(|c| (first.get(c).copied().unwrap_or(0.0) / total, *c))
        .collect();
    starts.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (share, c) in &starts[..6.min(starts.len())] {
        println!("{code}: {share:.1e} of words start with {c}");
    }
    for &a in &alpha {
        let after: String = alpha
            .iter()
            .filter(|&&b| rare(pairs.get(&(a, b))))
            .collect();
        println!("{code}: {a} then: {after}");
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if let [_, cmd, code, model] = &args[..]
        && cmd == "impossible"
    {
        return impossible(code, model);
    }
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
    if let [_, cmd, code, dump, out] = &args[..]
        && cmd == "count-wiki"
    {
        return count_wiki(code, dump, out);
    }
    let [_, corpus, out, codes @ ..] = &args[..] else {
        eprintln!("usage: build-models <corpus> <out-dir> [codes...]  (default: en ru)");
        eprintln!("       build-models gen-eval <corpus> <assets> <out.tsv>");
        eprintln!("       build-models gen-sentences <tatoeba-dir> <out-dir>");
        eprintln!("       build-models count-wiki <code> <dump.xml.bz2> <out.txt>");
        eprintln!("       build-models impossible <code> <model.dict.fst>");
        std::process::exit(2);
    };
    fs::create_dir_all(out).unwrap();
    let mut total = 0;
    for s in SPECS
        .iter()
        .filter(|s| codes.iter().any(|c| c == s.code) || (codes.is_empty() && s.lang.is_some()))
    {
        let code = s.code;
        // FrequencyWords list and/or Wikipedia counts: both are `word count` lines, so
        // concatenation sums them.
        let read =
            |kind: &str| fs::read_to_string(Path::new(corpus).join(format!("{code}_{kind}.txt")));
        let (full, wiki) = (read("full"), read("wiki"));
        assert!(
            full.is_ok() || wiki.is_ok(),
            "{code}: no corpus in {corpus}"
        );
        let text = full.unwrap_or_default() + &wiki.unwrap_or_default();
        let words = parse(&text, s);
        let dict = Path::new(out).join(format!("{code}.dict.fst"));
        let tri = Path::new(out).join(format!("{code}.tri.fst"));
        let (a, b) = (
            write_fst(
                &dict,
                thresholds(&words).into_iter().chain(words.iter().cloned()),
            ),
            write_fst(&tri, trigram_model(&words, s.v).into_iter()),
        );
        println!("{code}: {} words, dict {a} B, tri {b} B", words.len());
        assert!(a + b <= MAX_LANG_BYTES, "{code} exceeds 2 MB, lower top");
        total += a + b;
    }
    println!("total {total} B");
    assert!(total <= MAX_TOTAL_BYTES, "models exceed 20 MB");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn en() -> &'static Spec {
        &SPECS[0]
    }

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
        let w = parse("The 5\nthe 3\nb 5\nа1 9\nhello 10\nx\n", en());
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

    #[test]
    fn thresholds_survive_short_lists() {
        let t = thresholds(&[("a".into(), 7), ("b".into(), 3)]);
        assert!(t.iter().all(|(_, n)| *n == 3));
        assert!(thresholds(&[]).iter().all(|(_, n)| *n == 0));
    }

    #[test]
    fn alphabet_sizes_match_v() {
        for s in SPECS.iter().filter(|s| s.lang.is_none()) {
            assert_eq!(s.alpha.chars().count() as f64 + 1.0, s.v, "{}", s.code);
        }
    }

    #[test]
    fn normalizes_to_per_billion() {
        let uk = SPECS.iter().find(|s| s.code == "uk").unwrap();
        // total 4 tokens: "а" is 1/4 of the corpus.
        assert_eq!(
            parse("а 1\nб 3\n", uk),
            [("а".into(), 250_000_000), ("б".into(), 750_000_000)]
        );
    }

    #[test]
    fn strips_wiki_markup() {
        let mut d = 0;
        assert_eq!(
            strip_markup(
                "{{Infobox|x}}[[a|слова]] [[Файл:x.jpg|y]]<ref>тэкст</ref>",
                &mut d
            )
            .split_whitespace()
            .collect::<Vec<_>>(),
            ["слова", "тэкст"]
        );
    }
}
