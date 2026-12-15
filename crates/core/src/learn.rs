//! Self-learning user data: exceptions, autoreplace, learned words, per-app language prior.

use crate::detect::{Detector, Evidence, LEARNED_K};
use crate::engine::{LearnSink, Stat};
use crate::io;
use crate::layout::{KeyMap, Lang};
use crate::store::Data;
use std::collections::{BTreeSet, HashMap};
use std::ops::Bound;

pub const LEARNED_CAP: usize = 50_000;
/// Memory-only candidates; once full, new unknown words are not tracked.
const PENDING_CAP: usize = 10_000;
const MIN_CHARS: usize = 2;
const MAX_CHARS: usize = 24;
/// Adaptive thresholds (Task 28): the margin shift of a layout pair moves by ADAPT_STEP, once per
/// ADAPT_EVERY switches and manual conversions, within ±ADAPT_MAX. Up when over UNDO_HIGH of at
/// least ADAPT_EVERY switches were undone; down when under UNDO_LOW were undone and over MISS_HIGH
/// of the corrections were by hand. Past DECAY_AT switches (or manual conversions) the counts halve
/// and the shift steps back toward 0, so old habits fade.
const ADAPT_STEP: f32 = 0.05;
const ADAPT_MAX: f32 = 0.3;
const ADAPT_EVERY: u32 = 50;
const UNDO_HIGH: f32 = 0.02;
const UNDO_LOW: f32 = 0.005;
const MISS_HIGH: f32 = 0.1;
const DECAY_AT: u32 = 400;

pub struct UserData {
    exceptions: BTreeSet<String>,
    autoreplace: HashMap<String, String>,
    /// Per language, indexed by `Lang as usize`: lookups by `&str` without allocating.
    learned: Vec<HashMap<String, u32>>,
    pending: Vec<HashMap<String, u32>>,
    /// Accepted words per language (indexed by `Lang as usize`).
    app_prior: HashMap<String, Vec<u32>>,
    /// Adaptive thresholds per layout pair (from, to).
    stats: HashMap<(Lang, Lang), io::PairStats>,
    learning: bool,
    dirty: bool,
    dict: Detector,
    /// Size of the active set, for the app prior.
    n_active: u64,
}

/// Privacy filter for anything persisted: bounded length, letters of `lang` only.
fn storable(w: &str, lang: Lang) -> bool {
    (MIN_CHARS..=MAX_CHARS).contains(&w.chars().count()) && w.chars().all(|c| lang.is_letter(c))
}

/// One step of the adaptive margin shift (see ADAPT_STEP).
fn adapt(p: &mut io::PairStats) {
    let rate = |a: u32, b: u32| if b == 0 { 0.0 } else { a as f32 / b as f32 };
    let undo = rate(p.undos, p.switches);
    let miss = rate(p.manual, p.switches.saturating_add(p.manual));
    if p.switches >= ADAPT_EVERY && undo > UNDO_HIGH {
        p.shift += ADAPT_STEP;
    } else if undo < UNDO_LOW && miss > MISS_HIGH {
        p.shift -= ADAPT_STEP;
    }
    p.shift = p.shift.clamp(-ADAPT_MAX, ADAPT_MAX);
}

fn ix(l: Lang) -> usize {
    l as usize
}

fn per_lang() -> Vec<HashMap<String, u32>> {
    vec![HashMap::new(); Lang::ALL.len()]
}

/// "Learn from my text" (Task 30): word tokens in the text, new learned words, and distinct
/// words left out (dictionary words, seen once, not storable, already learned, over the cap).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LearnReport {
    pub words_seen: usize,
    pub added: usize,
    pub skipped: usize,
}

/// First step of "learn from my text", needs no lock: the words of the active layouts that pass
/// the privacy filter, are missing from `dict` and occur at least twice, for
/// `UserData::learn_words`. Only these words are kept, never the text. Tokens are split on
/// whitespace and left out when they are pieces of URLs, emails, code or base64 (a digit or one
/// of `/@:._=` inside, or camelCase), or typed in the wrong layout: a word whose reading in
/// another layout is a dictionary word (`ghbdtn`) would stop that word's correction.
pub fn text_words(text: &str, km: &KeyMap, dict: &Detector) -> (Vec<(String, Lang)>, LearnReport) {
    // Lowercase token -> (occurrences, looks like code).
    let mut seen: HashMap<String, (u32, bool)> = HashMap::new();
    let mut r = LearnReport::default();
    for t in text.split_whitespace() {
        let t = t.trim_matches(|c: char| !c.is_alphabetic());
        if t.is_empty() {
            continue;
        }
        r.words_seen += 1;
        let code = t.chars().any(|c| c.is_numeric() || "/@:._=".contains(c))
            || t.chars()
                .zip(t.chars().skip(1))
                .any(|(a, b)| a.is_lowercase() && b.is_uppercase());
        let e = seen.entry(t.to_lowercase()).or_default();
        *e = (e.0 + 1, e.1 || code);
    }
    let langs = km.langs();
    let wrong_layout = |w: &str, l: Lang| {
        langs
            .iter()
            .any(|&o| o != l && dict.is_dict_word(&km.convert(w, l, o), o))
    };
    let mut words = Vec::new();
    for (w, (n, code)) in seen {
        let before = words.len();
        if n >= 2 && !code {
            words.extend(
                langs
                    .iter()
                    .filter(|&&l| {
                        storable(&w, l) && !dict.is_dict_word(&w, l) && !wrong_layout(&w, l)
                    })
                    .map(|&l| (w.clone(), l)),
            );
        }
        r.skipped += (words.len() == before) as usize;
    }
    words.sort();
    (words, r)
}

/// Valid rows of one list, ready for `UserData::apply`.
#[derive(Debug, PartialEq)]
pub enum Parsed {
    Exceptions(Vec<String>),
    Autoreplace(Vec<(String, String)>),
    Learned(Vec<(String, Lang, u32)>),
}

impl Parsed {
    pub fn is_empty(&self) -> bool {
        match self {
            Parsed::Exceptions(v) => v.is_empty(),
            Parsed::Autoreplace(v) => v.is_empty(),
            Parsed::Learned(v) => v.is_empty(),
        }
    }
}

/// First step of an import, needs no lock: parses `text` (the list's file format). Learned
/// rows go through the same privacy filter as loaded ones; rows rejected there are reported
/// with line 0 (the reader keeps no line numbers for rows it parsed).
pub fn parse_import(kind: io::Kind, text: &str) -> (Parsed, io::Report) {
    match kind {
        io::Kind::Exceptions => {
            let (v, r) = io::read_words(text);
            (Parsed::Exceptions(v), r)
        }
        io::Kind::Autoreplace => {
            let (v, r) = io::read_pairs(text);
            (Parsed::Autoreplace(v), r)
        }
        io::Kind::Learned => {
            let (rows, mut r) = io::read_learned(text);
            let mut v = Vec::new();
            for (w, l, c) in rows {
                if storable(&w, l) {
                    v.push((w, l, c));
                } else {
                    r.errors.push((
                        0,
                        format!("\"{w}\": must be {MIN_CHARS}-{MAX_CHARS} letters of its language"),
                    ));
                }
            }
            (Parsed::Learned(v), r)
        }
    }
}

impl UserData {
    /// Loaded rows go through the same rules as live ones; non-conforming rows are skipped.
    /// `langs`: the active set; only their models are loaded.
    pub fn from_data(d: &Data, langs: &[Lang]) -> UserData {
        let mut u = UserData {
            exceptions: d
                .exceptions
                .iter()
                .filter_map(|w| io::normalize_word(w).ok())
                .collect(),
            autoreplace: d.autoreplace.iter().cloned().collect(),
            learned: per_lang(),
            pending: per_lang(),
            app_prior: HashMap::new(),
            stats: d
                .stats
                .iter()
                .map(|&(a, b, p)| {
                    let shift = p.shift.clamp(-ADAPT_MAX, ADAPT_MAX);
                    ((a, b), io::PairStats { shift, ..p })
                })
                .collect(),
            learning: d.settings.learning,
            dirty: false,
            dict: Detector::embedded(langs),
            n_active: langs.len() as u64,
        };
        for (a, l, c) in &d.app_prior {
            u.app_prior
                .entry(a.clone())
                .or_insert_with(|| vec![0; Lang::ALL.len()])[ix(*l)] = *c;
        }
        for (w, l, c) in &d.learned {
            let w = w.to_lowercase();
            if storable(&w, *l) && u.learned_len() < LEARNED_CAP {
                let slot = u.learned[ix(*l)].entry(w).or_insert(0);
                *slot = slot.saturating_add(*c);
            }
        }
        u
    }

    fn learned_len(&self) -> usize {
        self.learned.iter().map(HashMap::len).sum()
    }

    /// Replaces the user rows in `d`; `settings` and `warnings` stay as they are.
    pub fn write_into(&self, d: &mut Data) {
        d.exceptions = self.exceptions();
        d.autoreplace = self.autoreplace_pairs();
        d.learned = self.learned_rows();
        // Rows are written by `io::write_app_prior`, which sorts them; zero counts are left out.
        d.app_prior = self
            .app_prior
            .iter()
            .flat_map(|(a, v)| {
                Lang::ALL
                    .iter()
                    .filter(|&&l| v[ix(l)] > 0)
                    .map(move |&l| (a.clone(), l, v[ix(l)]))
            })
            .collect();
        d.stats = self.stats.iter().map(|(&(a, b), &p)| (a, b, p)).collect();
    }

    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn set_learning(&mut self, on: bool) {
        self.learning = on;
        if !on {
            self.pending.iter_mut().for_each(HashMap::clear);
        }
    }

    pub fn add_exception(&mut self, w: &str) -> Result<(), String> {
        let w = io::normalize_word(w)?;
        self.dirty |= self.exceptions.insert(w);
        Ok(())
    }

    pub fn remove_exception(&mut self, w: &str) {
        self.dirty |= self.exceptions.remove(&w.trim().to_lowercase());
    }

    pub fn set_autoreplace(&mut self, from: &str, to: &str) -> Result<(), String> {
        let (f, t) = io::normalize_pair(from, to)?;
        self.autoreplace.insert(f, t);
        self.dirty = true;
        Ok(())
    }

    pub fn remove_autoreplace(&mut self, from: &str) {
        self.dirty |= self
            .autoreplace
            .remove(&from.trim().to_lowercase())
            .is_some();
    }

    /// Also drops pending progress for the word.
    pub fn forget_learned(&mut self, word: &str, lang: Lang) {
        let w = word.trim().to_lowercase();
        self.pending[ix(lang)].remove(&w);
        self.dirty |= self.learned[ix(lang)].remove(&w).is_some();
    }

    /// Also resets the adaptive thresholds.
    pub fn clear_learned(&mut self) {
        self.pending.iter_mut().for_each(HashMap::clear);
        self.dirty |= self.learned_len() > 0;
        self.dirty |= !self.stats.is_empty();
        self.stats.clear();
        self.learned.iter_mut().for_each(HashMap::clear);
    }

    /// Sorted.
    pub fn exceptions(&self) -> Vec<String> {
        self.exceptions.iter().cloned().collect()
    }

    /// Sorted by `from`.
    pub fn autoreplace_pairs(&self) -> Vec<(String, String)> {
        let mut v: Vec<_> = self
            .autoreplace
            .iter()
            .map(|(f, t)| (f.clone(), t.clone()))
            .collect();
        v.sort();
        v
    }

    /// Sorted by (word, lang).
    pub fn learned_rows(&self) -> Vec<(String, Lang, u32)> {
        let mut v: Vec<_> = Lang::ALL
            .iter()
            .flat_map(|&l| {
                self.learned[ix(l)]
                    .iter()
                    .map(move |(w, c)| (w.clone(), l, *c))
            })
            .collect();
        v.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
        v
    }

    /// Second (locked) step of an import, after `parse_import`. Same semantics as `io::merge`:
    /// an existing key keeps its value and counts as a duplicate; `Replace` clears the list
    /// first. A `Replace` with no valid rows is refused without changes, so a bad, empty or
    /// wrong-kind file never wipes a list. Learned rows over `LEARNED_CAP` are reported with
    /// line 0. Works with learning off: an import is an explicit user action, not typing.
    pub fn apply(
        &mut self,
        parsed: Parsed,
        mode: io::Mode,
        r: &mut io::Report,
    ) -> Result<(), String> {
        let replace = matches!(mode, io::Mode::Replace);
        if replace && parsed.is_empty() {
            return Err(format!(
                "no valid rows ({} invalid), the list was left unchanged",
                r.errors.len()
            ));
        }
        let mut count = |fresh: bool| {
            if fresh {
                r.added += 1;
            } else {
                r.duplicates += 1;
            }
        };
        let mut over = 0;
        match parsed {
            Parsed::Exceptions(v) => {
                if replace {
                    self.exceptions.clear();
                }
                v.into_iter().for_each(|w| count(self.exceptions.insert(w)));
            }
            Parsed::Autoreplace(v) => {
                if replace {
                    self.autoreplace.clear();
                }
                for (f, t) in v {
                    let fresh = !self.autoreplace.contains_key(&f);
                    if fresh {
                        self.autoreplace.insert(f, t);
                    }
                    count(fresh);
                }
            }
            Parsed::Learned(v) => {
                if replace {
                    self.learned.iter_mut().for_each(HashMap::clear);
                }
                for (w, l, c) in v {
                    if self.learned[ix(l)].contains_key(&w) {
                        count(false);
                    } else if self.learned_len() < LEARNED_CAP {
                        self.learned[ix(l)].insert(w, c);
                        count(true);
                    } else {
                        over += 1;
                    }
                }
            }
        }
        if over > 0 {
            r.errors.push((
                0,
                format!("{over} row(s) over the {LEARNED_CAP}-word limit"),
            ));
        }
        self.dirty = true;
        Ok(())
    }

    /// Second (locked) step of "learn from my text", after `text_words`: each word gets the
    /// count LEARNED_K. Already learned ones and those over LEARNED_CAP are skipped. Works with
    /// learning off, like an import; the UI offers it only with learning on.
    pub fn learn_words(&mut self, words: Vec<(String, Lang)>, r: &mut LearnReport) {
        for (w, l) in words {
            let m = &self.learned[ix(l)];
            let known = m.get(&w).is_some_and(|&c| c >= LEARNED_K);
            if known || (!m.contains_key(&w) && self.learned_len() >= LEARNED_CAP) {
                r.skipped += 1;
            } else {
                self.learned[ix(l)].insert(w, LEARNED_K);
                r.added += 1;
                self.dirty = true;
            }
        }
    }

    /// One list in its canonical file format.
    pub fn export(&self, kind: io::Kind) -> String {
        match kind {
            io::Kind::Exceptions => io::write_words(&self.exceptions()),
            io::Kind::Autoreplace => io::write_pairs(&self.autoreplace_pairs()),
            io::Kind::Learned => io::write_learned(&self.learned_rows()),
        }
    }

    fn add_learned(&mut self, word: &str, lang: Lang, n: u32) {
        if !self.learning || !storable(word, lang) {
            return;
        }
        if !self.learned[ix(lang)].contains_key(word) && self.learned_len() >= LEARNED_CAP {
            // Rare, so a linear scan is fine: lowest count, ties -> lexicographically largest key.
            let evict = Lang::ALL
                .iter()
                .flat_map(|&l| self.learned[ix(l)].iter().map(move |(w, c)| (w, l, *c)))
                .min_by(|a, b| a.2.cmp(&b.2).then_with(|| (b.0, b.1).cmp(&(a.0, a.1))))
                .map(|(w, l, _)| (w.clone(), l));
            if let Some((w, l)) = evict {
                self.learned[ix(l)].remove(&w);
            }
        }
        let m = &mut self.learned[ix(lang)];
        match m.get_mut(word) {
            Some(c) => *c = c.saturating_add(n),
            None => {
                m.insert(word.to_string(), n);
            }
        }
        self.dirty = true;
    }
}

impl Evidence for UserData {
    fn is_exception(&self, w: &str) -> bool {
        self.exceptions.contains(w)
    }

    fn learned(&self, w: &str, lang: Lang) -> u32 {
        self.learned[ix(lang)].get(w).copied().unwrap_or(0)
    }

    /// (c_lang + 1) / (total + n_active), Laplace smoothing over the active languages.
    fn app_prior(&self, app: &str, lang: Lang) -> f32 {
        // shortcut: with no data the prior is 1/n, so 3-4 active languages raise the margin a
        // little (APP_BIAS * (0.5 - 1/n)); a pairwise prior needs the typed language in Evidence.
        let n_active = self.n_active;
        let v = self.app_prior.get(app);
        let c = v.map_or(0, |v| v[ix(lang)] as u64);
        let total: u64 = v.map_or(0, |v| v.iter().map(|&c| c as u64).sum());
        (c + 1) as f32 / (total + n_active) as f32
    }

    fn is_exception_prefix(&self, p: &str) -> bool {
        self.exceptions
            .range::<str, _>((Bound::Included(p), Bound::Unbounded))
            .next()
            .is_some_and(|e| e.starts_with(p))
    }

    fn margin_adj(&self, from: Lang, to: Lang) -> f32 {
        if !self.learning {
            return 0.0;
        }
        self.stats.get(&(from, to)).map_or(0.0, |p| p.shift)
    }
}

impl LearnSink for UserData {
    fn undo(&mut self, w: &str, lang: Lang) {
        self.add_learned(&w.to_lowercase(), lang, LEARNED_K / 2);
    }

    fn manual(&mut self, w: &str, lang: Lang) {
        self.add_learned(&w.to_lowercase(), lang, LEARNED_K / 2);
    }

    fn accepted(&mut self, w: &str, lang: Lang, app: &str) {
        if !self.learning {
            return;
        }
        if !self.app_prior.contains_key(app) {
            self.app_prior
                .insert(app.to_string(), vec![0; Lang::ALL.len()]);
        }
        let slot = &mut self.app_prior.get_mut(app).expect("just inserted")[ix(lang)];
        *slot = slot.saturating_add(1);
        self.dirty = true;
        let w = w.to_lowercase();
        if !storable(&w, lang)
            || self.learned[ix(lang)].contains_key(&w)
            || self.dict.is_dict_word(&w, lang)
        {
            return;
        }
        let pending_len = self.pending.iter().map(HashMap::len).sum::<usize>();
        let p = &mut self.pending[ix(lang)];
        let n = match p.get_mut(&w) {
            Some(n) => {
                *n += 1;
                *n
            }
            None if pending_len < PENDING_CAP => {
                p.insert(w.clone(), 1);
                1
            }
            None => return,
        };
        if n >= LEARNED_K {
            p.remove(&w);
            self.add_learned(&w, lang, LEARNED_K);
        }
    }

    fn autoreplace(&self, w: &str) -> Option<String> {
        self.autoreplace.get(&w.to_lowercase()).cloned()
    }

    fn count(&mut self, from: Lang, to: Lang, s: Stat) {
        if !self.learning {
            return;
        }
        let p = self.stats.entry((from, to)).or_default();
        match s {
            Stat::Switch => p.switches = p.switches.saturating_add(1),
            Stat::Undo => p.undos = p.undos.saturating_add(1),
            Stat::Manual => p.manual = p.manual.saturating_add(1),
        }
        self.dirty = true;
        if s != Stat::Undo
            && p.switches
                .saturating_add(p.manual)
                .is_multiple_of(ADAPT_EVERY)
        {
            adapt(p);
        }
        if p.switches > DECAY_AT || p.manual > DECAY_AT {
            (p.switches, p.undos, p.manual) = (p.switches / 2, p.undos / 2, p.manual / 2);
            p.shift -= p.shift.signum() * p.shift.abs().min(ADAPT_STEP);
        }
    }
}

#[cfg(test)]
mod tests;
