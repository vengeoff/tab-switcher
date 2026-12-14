//! Plain TXT/CSV import/export formats (also used on disk by `store`).

use crate::layout::Lang;
use std::collections::HashSet;

pub enum Mode {
    Merge,
    Replace,
}

/// The user lists that can be imported and exported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Exceptions,
    Autoreplace,
    Learned,
}

#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub added: usize,
    pub duplicates: usize,
    pub errors: Vec<(usize, String)>,
}

const MAX_WORD_CHARS: usize = 64;
const MAX_TO_CHARS: usize = 1024;

fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// Trim, lowercase, and validate a word/key. Shared by readers and add/edit paths so that
/// anything stored survives a write -> read round trip.
pub fn normalize_word(s: &str) -> Result<String, String> {
    let s = s.trim();
    if s.is_empty() {
        Err("empty".into())
    } else if s.starts_with('#') {
        Err("starts with '#'".into())
    } else if s.chars().count() > MAX_WORD_CHARS {
        Err(format!("longer than {MAX_WORD_CHARS} chars"))
    } else if s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        Err("whitespace or control character".into())
    } else if s.contains([',', ';']) {
        // Never part of a typed word; also makes a CSV imported as a word list fail as a whole.
        Err("contains a separator (',' or ';')".into())
    } else {
        Ok(s.to_lowercase())
    }
}

/// `from` goes through `normalize_word`; `to` is kept verbatim (case, spaces, commas).
pub fn normalize_pair(from: &str, to: &str) -> Result<(String, String), String> {
    let from = normalize_word(from)?;
    if to.trim().is_empty() {
        Err("empty replacement".into())
    } else if to.chars().count() > MAX_TO_CHARS {
        Err(format!("replacement longer than {MAX_TO_CHARS} chars"))
    } else if to.chars().any(|c| c.is_control() && c != '\n') {
        Err("control character in replacement".into())
    } else {
        Ok((from, to.to_string()))
    }
}

pub fn read_words(text: &str) -> (Vec<String>, Report) {
    let mut report = Report::default();
    let mut seen = HashSet::new();
    let mut words = Vec::new();
    for (i, line) in strip_bom(text).lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match normalize_word(line) {
            Err(e) => report.errors.push((i + 1, e)),
            Ok(w) if seen.insert(w.clone()) => words.push(w),
            Ok(_) => report.duplicates += 1,
        }
    }
    (words, report)
}

pub fn write_words(words: &[String]) -> String {
    let mut w: Vec<&str> = words.iter().map(String::as_str).collect();
    w.sort_unstable();
    w.dedup();
    w.iter().map(|x| format!("{x}\n")).collect()
}

/// Parses CSV into (1-based line, trimmed fields) rows. A first row equal to `header`
/// (case-insensitive) is skipped; malformed CSV records go to `report.errors`.
fn csv_rows(
    text: &str,
    header: &[&str],
    raw_col: Option<usize>,
    report: &mut Report,
) -> Vec<(usize, Vec<String>)> {
    let mut rdr = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .from_reader(strip_bom(text).as_bytes());
    let mut rows = Vec::new();
    for (n, rec) in rdr.records().enumerate() {
        match rec {
            Ok(r) => {
                let line = r.position().map_or(0, |p| p.line() as usize);
                let f: Vec<String> = r
                    .iter()
                    .enumerate()
                    .map(|(i, x)| if Some(i) == raw_col { x } else { x.trim() }.to_string())
                    .collect();
                let is_header = n == 0
                    && f.len() == header.len()
                    && f.iter()
                        .zip(header)
                        .all(|(a, b)| a.trim().eq_ignore_ascii_case(b));
                if !is_header {
                    rows.push((line, f));
                }
            }
            Err(e) => {
                let line = e.position().map_or(0, |p| p.line() as usize);
                report.errors.push((line, e.to_string()));
            }
        }
    }
    rows
}

fn write_csv(header: &[&str], rows: Vec<Vec<String>>) -> String {
    let mut w = csv::WriterBuilder::new().from_writer(Vec::new());
    w.write_record(header).expect("write to Vec");
    for r in rows {
        w.write_record(r).expect("write to Vec");
    }
    String::from_utf8(w.into_inner().expect("flush Vec")).expect("utf-8 in, utf-8 out")
}

pub fn read_pairs(text: &str) -> (Vec<(String, String)>, Report) {
    let mut report = Report::default();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (line, f) in csv_rows(text, &["from", "to"], Some(1), &mut report) {
        if f.len() != 2 {
            report.errors.push((line, "expected from,to".into()));
            continue;
        }
        match normalize_pair(&f[0], &f[1]) {
            Err(e) => report.errors.push((line, e)),
            Ok(p) if seen.insert(p.0.clone()) => out.push(p),
            Ok(_) => report.duplicates += 1,
        }
    }
    (out, report)
}

pub fn write_pairs(pairs: &[(String, String)]) -> String {
    let mut p = pairs.to_vec();
    p.sort();
    write_csv(
        &["from", "to"],
        p.into_iter().map(|(a, b)| vec![a, b]).collect(),
    )
}

pub fn read_learned(text: &str) -> (Vec<(String, Lang, u32)>, Report) {
    let mut report = Report::default();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (line, f) in csv_rows(text, &["word", "lang", "count"], None, &mut report) {
        let parsed = match f.as_slice() {
            [w, l, c] if normalize_word(w).is_ok() => Lang::from_code(&l.to_ascii_lowercase())
                .zip(c.parse::<u32>().ok())
                .map(|(l, c)| (w.to_lowercase(), l, c)),
            _ => None,
        };
        match parsed {
            None => {
                let codes: Vec<&str> = Lang::ALL.iter().map(|l| l.code()).collect();
                let msg = format!("expected word,{},count", codes.join("|"));
                report.errors.push((line, msg))
            }
            Some(row) if seen.insert((row.0.clone(), row.1)) => out.push(row),
            Some(_) => report.duplicates += 1,
        }
    }
    (out, report)
}

pub fn write_learned(rows: &[(String, Lang, u32)]) -> String {
    let mut r: Vec<_> = rows
        .iter()
        .map(|(w, l, c)| (w.clone(), l.code(), *c))
        .collect();
    r.sort();
    write_csv(
        &["word", "lang", "count"],
        r.into_iter()
            .map(|(w, l, c)| vec![w, l.into(), c.to_string()])
            .collect(),
    )
}

/// `app_prior.csv`: v2 `app,lang,count` (one row per app and language) or the v1 (wave 1)
/// header `app,en,ru` (one row per app), told apart by the header.
pub fn read_app_prior(text: &str) -> (Vec<(String, Lang, u32)>, Report) {
    let mut report = Report::default();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut rows = csv_rows(text, &["app", "lang", "count"], None, &mut report);
    let v1 = rows.first().is_some_and(|(_, f)| {
        f.len() == 3
            && f.iter()
                .zip(["app", "en", "ru"])
                .all(|(a, b)| a.eq_ignore_ascii_case(b))
    });
    if v1 {
        rows.remove(0);
    }
    for (line, f) in rows {
        let parsed = match f.as_slice() {
            [a, en, ru] if v1 && !a.is_empty() => en
                .parse()
                .ok()
                .zip(ru.parse().ok())
                .map(|(e, r)| vec![(a.clone(), Lang::En, e), (a.clone(), Lang::Ru, r)]),
            [a, l, c] if !v1 && !a.is_empty() => Lang::from_code(&l.to_ascii_lowercase())
                .zip(c.parse().ok())
                .map(|(l, c)| vec![(a.clone(), l, c)]),
            _ => None,
        };
        let Some(parsed) = parsed else {
            let want = if v1 { "app,en,ru" } else { "app,lang,count" };
            report.errors.push((line, format!("expected {want}")));
            continue;
        };
        for row in parsed {
            if seen.insert((row.0.clone(), row.1)) {
                out.push(row);
            } else {
                report.duplicates += 1;
            }
        }
    }
    (out, report)
}

/// Always the v2 format.
pub fn write_app_prior(rows: &[(String, Lang, u32)]) -> String {
    let mut r: Vec<_> = rows
        .iter()
        .map(|(a, l, c)| (a.clone(), l.code(), *c))
        .collect();
    r.sort();
    write_csv(
        &["app", "lang", "count"],
        r.into_iter()
            .map(|(a, l, c)| vec![a, l.into(), c.to_string()])
            .collect(),
    )
}

/// Corrections of one layout pair (from, to) for the adaptive thresholds (Task 28): counts
/// only, no words, and the margin shift they produced.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PairStats {
    /// Automatic switches from -> to.
    pub switches: u32,
    /// Of them, undone right away.
    pub undos: u32,
    /// Words the user converted from -> to by hand.
    pub manual: u32,
    pub shift: f32,
}

const STATS_HEADER: [&str; 6] = ["from", "to", "switches", "undos", "manual", "shift"];

/// `stats.csv`: `from,to,switches,undos,manual,shift`. The shift must be finite; its bounds
/// are the caller's (`learn`).
pub fn read_stats(text: &str) -> (Vec<(Lang, Lang, PairStats)>, Report) {
    let mut report = Report::default();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (line, f) in csv_rows(text, &STATS_HEADER, None, &mut report) {
        let lang = |c: &String| Lang::from_code(&c.to_ascii_lowercase());
        let parsed = match f.as_slice() {
            [a, b, s, u, m, x] => (|| {
                let p = PairStats {
                    switches: s.parse().ok()?,
                    undos: u.parse().ok()?,
                    manual: m.parse().ok()?,
                    shift: x.parse().ok().filter(|x: &f32| x.is_finite())?,
                };
                Some((lang(a)?, lang(b)?, p))
            })(),
            _ => None,
        };
        match parsed {
            None => report
                .errors
                .push((line, format!("expected {}", STATS_HEADER.join(",")))),
            Some(row) if seen.insert((row.0, row.1)) => out.push(row),
            Some(_) => report.duplicates += 1,
        }
    }
    (out, report)
}

pub fn write_stats(rows: &[(Lang, Lang, PairStats)]) -> String {
    let mut r = rows.to_vec();
    r.sort_by_key(|&(a, b, _)| (a.code(), b.code()));
    write_csv(
        &STATS_HEADER,
        r.into_iter()
            .map(|(a, b, p)| {
                vec![
                    a.code().into(),
                    b.code().into(),
                    p.switches.to_string(),
                    p.undos.to_string(),
                    p.manual.to_string(),
                    p.shift.to_string(),
                ]
            })
            .collect(),
    )
}

/// Adds items whose key is not present yet. An existing key keeps its current value and
/// counts as a duplicate (also for repeated keys inside `new`). `Replace` clears `into` first.
pub fn merge<T: Clone + PartialEq>(
    into: &mut Vec<T>,
    new: Vec<T>,
    key: impl Fn(&T) -> String,
    mode: Mode,
    report: &mut Report,
) {
    if matches!(mode, Mode::Replace) {
        into.clear();
    }
    let mut keys: HashSet<String> = into.iter().map(&key).collect();
    for item in new {
        if keys.insert(key(&item)) {
            into.push(item);
            report.added += 1;
        } else {
            report.duplicates += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(x: &str) -> String {
        x.to_string()
    }

    #[test]
    fn words_basic_rules() {
        let text = "\u{feff}# comment\r\n  Hello \r\n\r\nworld\nHELLO\n";
        let (w, r) = read_words(text);
        assert_eq!(w, vec![s("hello"), s("world")]);
        assert_eq!(r.duplicates, 1);
        assert!(r.errors.is_empty());
    }

    #[test]
    fn words_errors() {
        let long = "a".repeat(65);
        let text = format!("ok\ntwo words\n{long}\nta\tb\nbad\u{7}\nfine\n");
        let (w, r) = read_words(&text);
        assert_eq!(w, vec![s("ok"), s("fine")]);
        let lines: Vec<usize> = r.errors.iter().map(|e| e.0).collect();
        assert_eq!(lines, vec![2, 3, 4, 5]);
        let (w, r) = read_words(&"я".repeat(64));
        assert_eq!(w.len(), 1);
        assert!(r.errors.is_empty());
    }

    #[test]
    fn words_write_sorted_with_newline() {
        assert_eq!(write_words(&[s("b"), s("a")]), "a\nb\n");
        assert_eq!(write_words(&[]), "");
    }

    #[test]
    fn pairs_header_quotes_errors() {
        let text =
            "from,to\n\"a.b\",\"x \"\"y\"\"\"\nnoto\nfoo,bar\nFoo,baz\n,empty\n\"c,d\",sep\n";
        let (p, r) = read_pairs(text);
        assert_eq!(p, vec![(s("a.b"), s("x \"y\"")), (s("foo"), s("bar"))]);
        assert_eq!(r.duplicates, 1);
        let lines: Vec<usize> = r.errors.iter().map(|e| e.0).collect();
        assert_eq!(lines, vec![3, 6, 7]);
    }

    #[test]
    fn separators_rejected_in_words() {
        for w in ["from,to", "a;b", "word,lang,count"] {
            assert!(normalize_word(w).is_err(), "{w}");
        }
        // A CSV read as a word list has no valid rows at all.
        let (w, r) = read_words("from,to\nbtw,by_the_way\nomg,wow\n");
        assert!(w.is_empty());
        assert_eq!(r.errors.len(), 3);
    }

    #[test]
    fn pairs_without_header() {
        let (p, r) = read_pairs("\u{feff}a,b\r\nc,d\r\n");
        assert_eq!(p, vec![(s("a"), s("b")), (s("c"), s("d"))]);
        assert!(r.errors.is_empty());
    }

    #[test]
    fn learned_rules() {
        let text =
            "word,lang,count\nПривет,ru,3\nhello,EN,2\nbad,de,1\nx,en,-1\ny,en\nhello,en,9\n";
        let (l, r) = read_learned(text);
        assert_eq!(
            l,
            vec![(s("привет"), Lang::Ru, 3), (s("hello"), Lang::En, 2)]
        );
        assert_eq!(r.duplicates, 1);
        let lines: Vec<usize> = r.errors.iter().map(|e| e.0).collect();
        assert_eq!(lines, vec![4, 5, 6]);
    }

    #[test]
    fn app_prior_v1_to_v2_roundtrip() {
        use Lang::*;
        // Wave-1 file: one row per app.
        let (v, r) = read_app_prior("app,en,ru\ncom.b,1,2\ncom.a,3,0\ncom.b,9,9\nbad,x,1\n");
        assert_eq!(
            v,
            vec![
                (s("com.b"), En, 1),
                (s("com.b"), Ru, 2),
                (s("com.a"), En, 3),
                (s("com.a"), Ru, 0),
            ]
        );
        assert_eq!((r.duplicates, r.errors.len()), (2, 1));
        assert_eq!(r.errors[0].0, 5);
        let out = write_app_prior(&v);
        assert_eq!(
            out,
            "app,lang,count\ncom.a,en,3\ncom.a,ru,0\ncom.b,en,1\ncom.b,ru,2\n"
        );
        let (again, r) = read_app_prior(&out);
        assert!(r.errors.is_empty() && r.duplicates == 0, "{r:?}");
        assert_eq!(write_app_prior(&again), out);
        // Unknown language codes (a newer build) are row errors, not fatal.
        let (v, r) = read_app_prior("app,lang,count\ncom.a,EN,1\ncom.a,zz,4\n");
        assert_eq!(v, vec![(s("com.a"), En, 1)]);
        assert_eq!(r.errors, vec![(3, s("expected app,lang,count"))]);
    }

    #[test]
    fn stats_rules_and_roundtrip() {
        use Lang::*;
        let text = "from,to,switches,undos,manual,shift\nru,en,60,2,1,0.05\nEN,ru,1,0,0,-0.3\n\
                    en,ru,9,9,9,0\nen,zz,1,0,0,0\nen,ru,1,0,0\nru,en,1,1,1,NaN\nen,en,-1,0,0,0\n";
        let (v, r) = read_stats(text);
        let p = |switches, undos, manual, shift| PairStats {
            switches,
            undos,
            manual,
            shift,
        };
        assert_eq!(
            v,
            vec![(Ru, En, p(60, 2, 1, 0.05)), (En, Ru, p(1, 0, 0, -0.3))]
        );
        assert_eq!(r.duplicates, 1);
        let lines: Vec<usize> = r.errors.iter().map(|e| e.0).collect();
        assert_eq!(lines, vec![5, 6, 7, 8]);
        let out = write_stats(&v);
        assert_eq!(
            out,
            "from,to,switches,undos,manual,shift\nen,ru,1,0,0,-0.3\nru,en,60,2,1,0.05\n"
        );
        assert_eq!(write_stats(&read_stats(&out).0), out);
    }

    #[test]
    fn writers_canonical_and_roundtrip() {
        let pairs = vec![(s("b"), s("1,2")), (s("a"), s("x\ny"))];
        let out = write_pairs(&pairs);
        assert!(out.starts_with("from,to\na,"));
        assert_eq!(write_pairs(&read_pairs(&out).0), out);

        let learned = vec![
            (s("b"), Lang::Ru, 1),
            (s("a"), Lang::Ru, 2),
            (s("a"), Lang::En, 3),
        ];
        let out = write_learned(&learned);
        assert_eq!(out, "word,lang,count\na,en,3\na,ru,2\nb,ru,1\n");
        assert_eq!(write_learned(&read_learned(&out).0), out);

        let out = write_words(&[s("z"), s("a")]);
        assert_eq!(write_words(&read_words(&out).0), out);
    }

    #[test]
    fn pair_to_is_verbatim_and_roundtrips() {
        let pairs = vec![(s("k"), s("a, \"b\" c "))];
        let out = write_pairs(&pairs);
        assert_eq!(read_pairs(&out).0, pairs);
        assert_eq!(write_pairs(&read_pairs(&out).0), out);
        assert!(normalize_pair("a", "   ").is_err());
        assert!(normalize_pair("a", &"x".repeat(1025)).is_err());
        assert_eq!(normalize_pair(" A ", " B "), Ok((s("a"), s(" B "))));
    }

    #[test]
    fn leading_hash_rejected_and_reported() {
        assert!(normalize_word("#x").is_err());
        let (p, r) = read_pairs("#x,y\nok,z\n");
        assert_eq!(p, vec![(s("ok"), s("z"))]);
        assert_eq!(r.errors.len(), 1);
        assert_eq!(r.errors[0].0, 1);
        let (l, r) = read_learned("#x,en,1\n");
        assert!(l.is_empty() && r.errors.len() == 1);
    }

    #[test]
    fn merge_modes() {
        let mut r = Report::default();
        let mut v = vec![(s("a"), s("old"))];
        let new = vec![(s("a"), s("new")), (s("b"), s("x")), (s("b"), s("y"))];
        merge(&mut v, new.clone(), |p| p.0.clone(), Mode::Merge, &mut r);
        assert_eq!(v, vec![(s("a"), s("old")), (s("b"), s("x"))]);
        assert_eq!((r.added, r.duplicates), (1, 2));

        let mut r = Report::default();
        merge(&mut v, new, |p| p.0.clone(), Mode::Replace, &mut r);
        assert_eq!(v, vec![(s("a"), s("new")), (s("b"), s("x"))]);
        assert_eq!((r.added, r.duplicates), (2, 1));
    }

    #[test]
    fn real_defaults_have_no_errors() {
        for t in [
            include_str!("../../../assets/defaults/exceptions-en.txt"),
            include_str!("../../../assets/defaults/exceptions-ru.txt"),
        ] {
            let (w, r) = read_words(t);
            assert!(r.errors.is_empty(), "{:?}", r.errors);
            assert!(w.len() > 100);
        }
    }
}
