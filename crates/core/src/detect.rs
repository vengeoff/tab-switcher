use crate::layout::{KeyMap, Lang, MAX_LANGS, Script};
use fst::{Automaton, IntoStreamer, Streamer};

/// (dict, trigrams) of a language, embedded. Only the pages of a loaded model are ever read:
/// the rest of the binary's model bytes never become resident.
macro_rules! model {
    ($c:literal) => {
        (
            &include_bytes!(concat!("../../../assets/models/", $c, ".dict.fst"))[..],
            &include_bytes!(concat!("../../../assets/models/", $c, ".tri.fst"))[..],
        )
    };
}

/// Dictionary word score: DICT_BASE + DICT_W * log10(count).
const DICT_BASE: f32 = -0.5;
const DICT_W: f32 = 0.25;
/// Penalty per letter one reading loses to outer stripping while the other reading keeps it.
const STRAY: f32 = 1.0;
/// Switch when score(other) - score(typed) exceeds this.
const MARGIN: f32 = 0.8;
/// MARGIN shrinks by APP_BIAS * (P(other | app) - 0.5).
const APP_BIAS: f32 = 0.5;
/// MARGIN shrinks by this when the previous word is in the other language. Not raised when it is
/// in the typed one: every raise tried (0.05-0.5) loses code-switched words typed in the previous
/// word's layout (`PDF`, `Kubernetes` after a Russian word) in the `mixed` eval.
const CTX_BIAS: f32 = 0.5;
/// MARGIN grows by this in a strict app (terminals, code editors; Task 27).
const STRICT_BIAS: f32 = 0.5;
/// Low-confidence hint (Task 29): a kept word whose other reading wins by more than MARGIN - HINT_BAND.
const HINT_BAND: f32 = 0.3;
/// A negative adaptive shift (Task 28) never takes the margin below this, or below the unshifted
/// margin if that is lower already: at -0.3 plus the context bonus it reached 0 and switched
/// words whose other reading was no better (`enzym` -> `утянь`).
const ADAPT_FLOOR: f32 = 0.3;
/// Several readings would switch: the best one wins only by this much `score` over the next.
/// Not tuned yet: no shipped language pair shares a script.
const MULTI_MARGIN: f32 = 0.8;
/// Never switch to a reading scoring below this (URLs, file names: `google.com`).
const MIN_OTHER: f32 = -1.9;
/// Typed with punctuation inside and at most this many letters after stripping (`a.m.`, `Ph.D.`)
/// is replaced only by a dictionary word.
const ABBR_MAX: usize = 4;
/// Length-2 words switch only to one of the top N dictionary words.
pub const TOP_SHORT: usize = 5_000;
/// A typed dictionary word yields to an other reading at least this many times more frequent
/// (subtitle junk: `dct` vs `все`), counts per 10^9 tokens. Not lower: 300 switches `celt` to `суде`
/// (docs/eval.md, Task 31B).
pub const FREQ_RATIO: u64 = 1_000;
/// Length 2 only: against one of the top TOP_TINY words this ratio suffices (`lf` vs `да` is 63x).
pub const TOP_TINY: usize = 100;
const FREQ_RATIO_TINY: u64 = 30;
/// Early switch: minimum prefix length. 4, not 3: a 4-letter acronym (`tldr`) is complete and hits the exception list before it can be switched.
const PREFIX_MIN: usize = 4;
/// Early switch: the other reading must start one of the top N dictionary words.
pub const TOP_PREFIX: usize = 50_000;
/// Retro fix (Task 24): the short word's reading must be one of the top N words of the target
/// language and the typed form must not be one of its own.
pub const TOP_RETRO: usize = 1_000;
/// Early switch: a typed trigram at least this costly (-log10 P * 1000) marks garbage.
const PREFIX_TRI_COST: u64 = 3_000;
/// Typo tolerance (Task 25): when neither reading is a dictionary word, a reading of TYPO_MIN to
/// TYPO_MAX letters one keyboard typo away from a word scores as that word less TYPO_PENALTY.
const TYPO_MIN: usize = 5;
const TYPO_MAX: usize = 16;
const TYPO_PENALTY: f32 = 2.0;

/// Service keys of the model files (they sort before every word): the unseen-trigram cost in
/// `*.tri.fst`; the counts at ranks TOP_TINY, TOP_SHORT, TOP_PREFIX and TOP_RETRO in `*.dict.fst`.
pub const KEY_FLOOR: &str = "\u{1}";
pub const KEY_TOP_TINY: &str = "\u{2}";
pub const KEY_TOP_SHORT: &str = "\u{3}";
pub const KEY_TOP_PREFIX: &str = "\u{4}";
pub const KEY_TOP_RETRO: &str = "\u{5}";

pub struct LangModel {
    dict: fst::Map<&'static [u8]>,
    tri: fst::Map<&'static [u8]>,
    /// Cost of an unseen trigram.
    floor: u64,
    /// Counts at ranks TOP_TINY, TOP_SHORT, TOP_PREFIX and TOP_RETRO.
    top_tiny: u64,
    top_short: u64,
    top_prefix: u64,
    top_retro: u64,
}

impl LangModel {
    fn new(lang: Lang) -> LangModel {
        let (dict, tri) = match lang {
            Lang::En => model!("en"),
            Lang::Ru => model!("ru"),
            Lang::Uk => model!("uk"),
            Lang::Be => model!("be"),
            Lang::Kk => model!("kk"),
            Lang::De => model!("de"),
            Lang::Pl => model!("pl"),
            #[cfg(test)]
            Lang::Xx => model!("ru"),
        };
        let dict = fst::Map::new(dict).expect("embedded dict");
        let tri = fst::Map::new(tri).expect("embedded trigrams");
        let key = |m: &fst::Map<&[u8]>, k| m.get(k).expect("model service key");
        LangModel {
            floor: key(&tri, KEY_FLOOR),
            top_tiny: key(&dict, KEY_TOP_TINY),
            top_short: key(&dict, KEY_TOP_SHORT),
            top_prefix: key(&dict, KEY_TOP_PREFIX),
            top_retro: key(&dict, KEY_TOP_RETRO),
            dict,
            tri,
        }
    }

    /// Dictionary count, trying `ё` as `е` when the exact form is missing.
    fn count(&self, w: &str) -> Option<u64> {
        self.dict.get(w).or_else(|| {
            w.contains('ё')
                .then(|| self.dict.get(w.replace('ё', "е")))
                .flatten()
        })
    }

    /// (sum, max, n) of trigram costs over `^^w` plus `$` when `end`.
    fn costs(&self, w: &str, end: bool) -> (u64, u64, u64) {
        let (mut a, mut b) = ('^', '^');
        let (mut sum, mut max, mut n) = (0, 0, 0);
        for c in w.chars().chain(end.then_some('$')) {
            let mut buf = [0u8; 12];
            let mut len = 0;
            for ch in [a, b, c] {
                len += ch.encode_utf8(&mut buf[len..]).len();
            }
            let cost = self.tri.get(&buf[..len]).unwrap_or(self.floor);
            (sum, max, n) = (sum + cost, max.max(cost), n + 1);
            (a, b) = (b, c);
        }
        (sum, max, n)
    }

    fn has_prefix(&self, p: &str, min_count: u64) -> bool {
        let mut s = self
            .dict
            .search(fst::automaton::Str::new(p).starts_with())
            .into_stream();
        while let Some((_, c)) = s.next() {
            if c >= min_count {
                return true;
            }
        }
        false
    }
}

pub struct Detector {
    /// Indexed by `Lang as usize`; None for languages not loaded.
    models: Vec<Option<LangModel>>,
    /// Adjacent keys for typo tolerance; without it only drops, doubles and swaps are tried.
    keymap: Option<KeyMap>,
}

fn dict_score(count: u64) -> f32 {
    DICT_BASE + DICT_W * (count as f32).log10()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Decision {
    Keep,
    /// Kept, but the other reading came within HINT_BAND of the margin.
    Hint,
    Switch,
}

/// Context of the word beyond its own letters.
#[derive(Clone, Copy, Debug, Default)]
pub struct Ctx {
    /// Language of the previous word (Task 23).
    pub prev: Option<Lang>,
    /// Stricter switching for the app (Task 27).
    pub strict: bool,
    /// Layout used last per `Script` (by `Script as usize`): picks among layouts that read the
    /// same text (`привет` in RU and UK) or nearly as well (`decide`).
    pub recent: [Option<Lang>; 2],
}

/// Whether a pair of layouts switches on its own or only by the hotkey.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PairMode {
    Auto,
    ManualOnly,
}

/// From the per-pair table of `tests/eval.rs` (docs/eval.md), reviewed by hand: `Auto` only for
/// a pair at the bar (precision >= 99.5%, recall >= 95%, no false early switch).
pub fn pair_mode(a: Lang, b: Lang) -> PairMode {
    use Lang::*;
    match (a.min(b), a.max(b)) {
        (En, Ru) | (En, Uk) | (En, Be) | (Ru, De) | (Ru, Pl) => PairMode::Auto,
        _ => PairMode::ManualOnly,
    }
}

/// User-specific evidence; implemented by learn::UserData in Task 7. Default impl = no evidence.
pub trait Evidence {
    fn is_exception(&self, _word_lower: &str) -> bool {
        false
    }
    fn learned(&self, _word_lower: &str, _lang: Lang) -> u32 {
        0
    }
    fn app_prior(&self, _app: &str, _lang: Lang) -> f32 {
        0.5
    }
    /// True when `prefix_lower` starts an exception word (no early switch toward it).
    fn is_exception_prefix(&self, _prefix_lower: &str) -> bool {
        false
    }
    /// Learned shift of the margin for switching `from` -> `to` (Task 28): positive is stricter.
    fn margin_adj(&self, _from: Lang, _to: Lang) -> f32 {
        0.0
    }
}

pub const LEARNED_K: u32 = 4;

fn margin(ev: &dyn Evidence, app: &str, other_lang: Lang) -> f32 {
    MARGIN - APP_BIAS * (ev.app_prior(app, other_lang) - 0.5)
}

fn ctx_prior(ctx: Ctx, other_lang: Lang) -> f32 {
    if ctx.prev == Some(other_lang) {
        CTX_BIAS
    } else {
        0.0
    }
}

/// Of layouts that read the same text: `ctx.prev`, else the layout of that script used last,
/// else an Auto partner of `typed_lang`, else the best score. By score alone RU wins a
/// Ukrainian word and EN a German one, and the next word is then stuck in a ManualOnly pair.
fn pick_layout<'a>(
    group: impl Iterator<Item = &'a (Lang, &'a str, f32)> + Clone,
    typed_lang: Lang,
    ctx: Ctx,
) -> Option<Lang> {
    let find = |f: &dyn Fn(Lang) -> bool| group.clone().find(|c| f(c.0)).map(|c| c.0);
    find(&|l| ctx.prev == Some(l))
        .or_else(|| find(&|l| ctx.recent[l.script() as usize] == Some(l)))
        .or_else(|| find(&|l| pair_mode(typed_lang, l) == PairMode::Auto))
        .or_else(|| {
            group
                .clone()
                .max_by(|a, b| a.2.total_cmp(&b.2))
                .map(|c| c.0)
        })
}

/// Lowercase, strip outer non-letters; false when a non-letter other than `-` (and `'` where
/// `Lang::apostrophe`) is left inside. Typographic apostrophes (`ʼ` on the Ukrainian key, `’`) read as `'`.
pub(crate) fn clean(word: &str, lang: Lang) -> (String, bool) {
    let mut lower = word.to_lowercase();
    if lower.contains(['ʼ', '’']) {
        lower = lower.replace(['ʼ', '’'], "'");
    }
    let w = lower.trim_matches(|c| !lang.is_letter(c));
    let ok = w
        .chars()
        .all(|c| lang.is_letter(c) || c == '-' || (c == '\'' && lang.apostrophe()));
    (w.to_string(), ok)
}

/// Digits, or in Latin a capital between lowercase letters (`getValue`, `iPhone`): never
/// switched. Identifiers are Latin: Cyrillic camel case is one typed in the wrong layout
/// (`гыуУааусе` is `useEffect`).
fn code_like(typed: &str, lang: Lang) -> bool {
    let latin = lang.script() == Script::Latin;
    let (mut a, mut b) = (' ', ' ');
    let mut camel = false;
    for c in typed.chars() {
        if c.is_numeric() {
            return true;
        }
        camel |= latin && a.is_lowercase() && b.is_uppercase() && c.is_lowercase();
        (a, b) = (b, c);
    }
    camel
}

/// Letter patterns that no word outside the dictionary has.
fn impossible(w: &str, lang: Lang) -> bool {
    let mut it = w.chars();
    let (mut a, mut b) = (it.next(), it.next());
    for c in it {
        if a == b && b == Some(c) {
            return true;
        }
        (a, b) = (b, Some(c));
    }
    match lang {
        Lang::Ru => w.starts_with(['ъ', 'ь', 'ы']),
        // From `build-models impossible <code>`: starts of at most ~2e-4 of the corpus tokens.
        Lang::Uk => w.starts_with('ь'),
        Lang::Be => w.starts_with(['ь', 'ы']),
        Lang::Kk => w.starts_with(['ё', 'ъ', 'ь', 'ң']),
        Lang::De => w.starts_with('ß'),
        Lang::Pl => w.starts_with(['ń', 'ą', 'ę']),
        #[cfg(test)]
        Lang::Xx => impossible(w, Lang::Ru),
        Lang::En => w.chars().count() >= 5 && !w.contains(['a', 'e', 'i', 'o', 'u', 'y']),
    }
}

impl Detector {
    /// Models of `langs`; the others stay unloaded (asking about them panics).
    pub fn embedded(langs: &[Lang]) -> Detector {
        let mut models: Vec<Option<LangModel>> = Vec::new();
        for &l in langs {
            if models.len() <= l as usize {
                models.resize_with(l as usize + 1, || None);
            }
            models[l as usize] = Some(LangModel::new(l));
        }
        Detector {
            models,
            keymap: None,
        }
    }

    /// The physical layouts, for adjacent-key typos.
    pub fn set_keymap(&mut self, km: KeyMap) {
        self.keymap = Some(km);
    }

    /// Best count of a dictionary word one keyboard typo away from `w`: a letter replaced by
    /// one on an adjacent key, one letter dropped or doubled (`helo` -> `hello`), two neighbours
    /// swapped. Not an arbitrary inserted letter (33 lookups per position). At most 9 lookups
    /// per letter: about 150 for TYPO_MAX. Only top-TOP_SHORT words count: a subtitle-junk
    /// word nearby would make a right word missing from the dictionary read as a word in the
    /// other layout (`Шойгу` -> `Ijque`, `Ryzen` -> `кнут`), or garbage typed in the wrong
    /// layout read as one (`hsdrt`). Apostrophes are skipped: the dictionaries store `dont`.
    fn near_count(&self, m: &LangModel, w: &str, lang: Lang) -> Option<u64> {
        let cs: Vec<char> = w.chars().collect();
        let mut v = cs.clone();
        let mut s = String::with_capacity(w.len() + 4);
        let mut best = None;
        let mut look = |v: &[char]| {
            s.clear();
            s.extend(v.iter().filter(|&&c| c != '\''));
            best = best.max(m.count(&s).filter(|&c| c >= m.top_short));
        };
        for (i, &c) in cs.iter().enumerate() {
            v.remove(i);
            look(&v);
            v.insert(i, c);
            v.insert(i, c);
            look(&v);
            v.remove(i);
            if cs.get(i + 1).is_some_and(|&d| d != c) {
                v.swap(i, i + 1);
                look(&v);
                v.swap(i, i + 1);
            }
            for n in self.keymap.iter().flat_map(|km| km.near(lang, c)) {
                v[i] = n;
                look(&v);
            }
            v[i] = c;
        }
        best
    }

    /// True when the model of `lang` is loaded.
    pub fn covers(&self, lang: Lang) -> bool {
        self.models.get(lang as usize).is_some_and(Option::is_some)
    }

    fn model(&self, lang: Lang) -> &LangModel {
        self.models
            .get(lang as usize)
            .and_then(Option::as_ref)
            .unwrap_or_else(|| panic!("no model loaded for {lang:?}"))
    }

    /// Exact dictionary lookup (with the `ё` -> `е` fallback `decide` uses).
    pub fn is_dict_word(&self, word_lower: &str, lang: Lang) -> bool {
        self.model(lang).count(word_lower).is_some()
    }

    pub fn score(&self, word: &str, lang: Lang) -> f32 {
        let (w, ok) = clean(word, lang);
        self.score_clean(&w, ok, lang)
    }

    fn score_clean(&self, w: &str, ok: bool, lang: Lang) -> f32 {
        if !ok || w.is_empty() {
            return f32::NEG_INFINITY;
        }
        let m = self.model(lang);
        if let Some(c) = m.count(w) {
            return dict_score(c);
        }
        // Contractions and hyphen words are stored without the mark (`were`, `wont`, `чтото`).
        if w.contains(['\'', '-'])
            && let Some(c) = m.count(&w.replace(['\'', '-'], ""))
        {
            return dict_score(c);
        }
        if impossible(w, lang) {
            return f32::NEG_INFINITY;
        }
        let (sum, _, n) = m.costs(w, true);
        -(sum as f32) / (n as f32) / 1000.0
    }

    /// The reading `score` likes best (the first on a tie); None only for no candidates.
    pub fn best_reading(&self, cands: &[(Lang, &str)]) -> Option<Lang> {
        let mut best: Option<(Lang, f32)> = None;
        for &(l, r) in cands {
            let s = self.score(r, l);
            if best.is_none_or(|(_, b)| s > b) {
                best = Some((l, s));
            }
        }
        best.map(|b| b.0)
    }

    /// None = keep; Some(l) = switch to layout `l`. `cands`: the same keys read in the other
    /// layouts. Every reading that would win against `typed` alone (`decide_pair`) is a
    /// candidate; a reading equal to `typed` never is, nor a ManualOnly reading an Auto layout
    /// shares. One candidate wins outright. Layouts that read the same text are one candidate
    /// (`pick_layout`); of several texts, the best `score` wins by MULTI_MARGIN, else `ctx.prev`
    /// or else the layout in `ctx.recent` if it is one of them (`правилами` in RU and `правіламі`
    /// in BE), else keep.
    pub fn decide(
        &self,
        typed: &str,
        typed_lang: Lang,
        cands: &[(Lang, &str)],
        ev: &dyn Evidence,
        app: &str,
        ctx: Ctx,
    ) -> Option<Lang> {
        // A ManualOnly layout reading the same text as an Auto one is never picked: the engine
        // drops it, and the word would stay unfixed when `ctx.recent` names it (KK next to RU).
        let auto = |l| pair_mode(typed_lang, l) == PairMode::Auto;
        let shadowed = |l, o| !auto(l) && cands.iter().any(|&(a, ra)| a != l && ra == o && auto(a));
        let mut sw = [(Lang::En, "", 0.0); MAX_LANGS];
        let mut k = 0;
        for &(l, o) in cands {
            if o == typed
                || shadowed(l, o)
                || self.decide_pair(typed, typed_lang, o, l, ev, app, ctx) != Decision::Switch
            {
                continue;
            }
            if cands.len() == 1 {
                return Some(l);
            }
            sw[k] = (l, o, self.score(o, l));
            k += 1;
        }
        let sw = &sw[..k];
        let (mut best, mut second, mut n) = (None, f32::NEG_INFINITY, 0);
        for (i, &(_, o, _)) in sw.iter().enumerate() {
            if sw[..i].iter().any(|c| c.1 == o) {
                continue;
            }
            n += 1;
            let s = sw
                .iter()
                .filter(|c| c.1 == o)
                .fold(f32::NEG_INFINITY, |m, c| m.max(c.2));
            match best {
                Some((_, b)) if b >= s => second = second.max(s),
                _ => {
                    second = best.map_or(second, |(_, b)| b);
                    best = Some((o, s));
                }
            }
        }
        let (o, b) = best?;
        if n == 1 || b - second > MULTI_MARGIN {
            pick_layout(sw.iter().filter(|c| c.1 == o), typed_lang, ctx)
        } else {
            let named = |f: &dyn Fn(Lang) -> bool| sw.iter().find(|c| f(c.0)).map(|c| c.0);
            named(&|l| ctx.prev == Some(l))
                .or_else(|| named(&|l| ctx.recent[l.script() as usize] == Some(l)))
        }
    }

    /// Low-confidence hint (Task 29), for a word `decide` kept: the first reading that came
    /// within HINT_BAND of switching. Same arguments as `decide`.
    pub fn hint(
        &self,
        typed: &str,
        typed_lang: Lang,
        cands: &[(Lang, &str)],
        ev: &dyn Evidence,
        app: &str,
        ctx: Ctx,
    ) -> Option<Lang> {
        cands
            .iter()
            .find(|&&(l, o)| {
                o != typed
                    && self.decide_pair(typed, typed_lang, o, l, ev, app, ctx) == Decision::Hint
            })
            .map(|c| c.0)
    }

    /// `typed` in `typed_lang` against one reading `other` in `other_lang`.
    #[allow(clippy::too_many_arguments)]
    fn decide_pair(
        &self,
        typed: &str,
        typed_lang: Lang,
        other: &str,
        other_lang: Lang,
        ev: &dyn Evidence,
        app: &str,
        ctx: Ctx,
    ) -> Decision {
        use Decision::*;
        if code_like(typed, typed_lang) {
            return Keep;
        }
        let ((t, t_ok), (o, o_ok)) = (clean(typed, typed_lang), clean(other, other_lang));
        let (tn, on) = (t.chars().count(), o.chars().count());
        // Typed needs a letter of its own; the length rule uses the longer reading because outer
        // typed punctuation can be letters of the other layout (`'nj` -> `это`).
        if tn == 0 || tn.max(on) <= 1 {
            return Keep;
        }
        if ev.is_exception(&t) || ev.learned(&t, typed_lang) >= LEARNED_K {
            return Keep;
        }
        let (tm, om) = (self.model(typed_lang), self.model(other_lang));
        let t_count = if t_ok { tm.count(&t) } else { None };
        let o_count = if o_ok { om.count(&o) } else { None };
        // A learned reading wins, but over a top typed word only if learned twice (2K: one hand
        // convert adds K/2) or typed in caps like the convert that taught it (`МЫ` -> `VS`).
        let lo = ev.learned(&o, other_lang);
        if lo >= LEARNED_K
            && (t_count.is_none_or(|c| c < tm.top_short)
                || lo >= 2 * LEARNED_K
                || !typed.chars().any(char::is_lowercase))
        {
            return Switch;
        }
        let rarer = |r: u64| {
            t_count
                .zip(o_count)
                .is_some_and(|(t, o)| o >= t.saturating_mul(r))
        };
        if tn.max(on) == 2 {
            let o_top = |n| o_count.is_some_and(|c| c >= n);
            let switch = o_top(om.top_short)
                && (t_count.is_none()
                    || rarer(FREQ_RATIO)
                    || (o_top(om.top_tiny) && rarer(FREQ_RATIO_TINY)));
            return if switch { Switch } else { Keep };
        }
        // A dictionary word that explains every typed letter is kept unless the other is far more
        // frequent; always if some of its letters read as punctuation there (`беру` is `,the`).
        if t_count.is_some() && tn >= on {
            return if tn == on && rarer(FREQ_RATIO) {
                Switch
            } else {
                Keep
            };
        }
        // Brackets or quotes around a typed dictionary word are letters in the other layout
        // (`["derive"]` reads `хЭвукшмуЭъ`): only a dictionary word there wins.
        if t_count.is_some() && tn >= 3 && o_count.is_none() {
            return Keep;
        }
        if !t_ok && tn <= ABBR_MAX && o_count.is_none() {
            return Keep;
        }
        // Neither reading is a word: a typo in either, the right layout included, still reads as
        // one. Both readings need TYPO_MIN..=TYPO_MAX letters (`lisy.` must not read `дшыню`).
        let typo = t_count.is_none()
            && o_count.is_none()
            && [tn, on].iter().all(|n| (TYPO_MIN..=TYPO_MAX).contains(n));
        let near = |w: &str, ok: bool, m: &LangModel, l: Lang| {
            (typo && ok)
                .then(|| self.near_count(m, w, l))
                .flatten()
                .map_or(f32::NEG_INFINITY, |c| dict_score(c) - TYPO_PENALTY)
        };
        let so = self
            .score_clean(&o, o_ok, other_lang)
            .max(near(&o, o_ok, om, other_lang))
            - STRAY * tn.saturating_sub(on) as f32;
        let stray_t = STRAY * on.saturating_sub(tn) as f32;
        let base = margin(ev, app, other_lang) - ctx_prior(ctx, other_lang)
            + if ctx.strict { STRICT_BIAS } else { 0.0 };
        let m = (base + ev.margin_adj(typed_lang, other_lang)).max(base.min(ADAPT_FLOOR));
        let wins = |st: f32, m: f32| so >= MIN_OTHER && so - st > m;
        // Switch only if `so` beats both typed scores; the typed typo search runs only then.
        let st = self.score_clean(&t, t_ok, typed_lang) - stray_t;
        let near_t = || near(&t, t_ok, tm, typed_lang) - stray_t;
        if wins(st, m) && wins(near_t(), m) {
            Switch
        } else if tn >= 3 && wins(st, m - HINT_BAND) && wins(near_t(), m - HINT_BAND) {
            Hint
        } else {
            Keep
        }
    }

    /// Retro fix (Task 24): `typed`, a short word kept as typed in `typed_lang`, switches along
    /// with the next word to `to` when `reading` is a top word there and `typed` has a letter of
    /// its own, is no top word, no frequent dictionary word (FREQ_RATIO), no exception and not
    /// learned in its own language.
    pub fn retro(
        &self,
        typed: &str,
        typed_lang: Lang,
        reading: &str,
        to: Lang,
        ev: &dyn Evidence,
    ) -> bool {
        let o = reading.to_lowercase();
        let (tm, om) = (self.model(typed_lang), self.model(to));
        let Some(oc) = om.count(&o).filter(|&c| c >= om.top_retro) else {
            return false;
        };
        // A letter of its own is needed: `'` and `;` are quotes and punctuation, not `э`, `ж`.
        let (c, _) = clean(typed, typed_lang);
        if c.is_empty() || ev.is_exception(&c) || ev.learned(&c, typed_lang) >= LEARNED_K {
            return false;
        }
        // The typed text as is: `,s` (`бы`) is no word even though `s` is. A typed dictionary
        // word of 2+ letters yields only to a reading FREQ_RATIO times more frequent, as in
        // `decide_pair`: `ем`/`tv` (22x), `dj`/`во` (22x), `лун`/`key` (160x) and `рук`/`her`
        // (270x) stay. 300 is the smallest ratio that keeps them all in the eval; 1000 leaves
        // room. One-letter forms are exempt: single letters are frequent subtitle noise (`c`
        // for `с` is only 40x), and real one-letter words (`a`, `I`, `в`, `и`) read as no top
        // word of the other language.
        let t = typed.to_lowercase();
        tm.count(&t).is_none_or(|tc| {
            tc < tm.top_retro && (t.chars().count() < 2 || oc >= tc.saturating_mul(FREQ_RATIO))
        })
    }

    /// Mid-word early switch, only with very high confidence: the typed prefix is garbage that
    /// starts no word, and a reading of the same length starts a frequent word. Several such
    /// readings: `ctx.prev` if it is one of them, else none.
    pub fn decide_prefix(
        &self,
        typed: &str,
        typed_lang: Lang,
        cands: &[(Lang, &str)],
        ev: &dyn Evidence,
        ctx: Ctx,
    ) -> Option<Lang> {
        let n = typed.chars().count();
        if ctx.strict || n < PREFIX_MIN || code_like(typed, typed_lang) {
            return None;
        }
        // Both readings must be pure letters: no stripping, nothing implausible (so typed has >= PREFIX_MIN letters).
        let letters = |w: &str, l: Lang| {
            let (c, ok) = clean(w, l);
            (ok && c.chars().count() == n).then_some(c)
        };
        let t = letters(typed, typed_lang)?;
        // Cheap first: a reading with punctuation inside rules out most words.
        let ok = |l, o: &str| o != typed && letters(o, l).is_some();
        if !cands.iter().any(|&(l, o)| ok(l, o))
            || ev.is_exception(&t)
            || ev.is_exception_prefix(&t)
            || ev.learned(&t, typed_lang) >= LEARNED_K
        {
            return None;
        }
        let tm = self.model(typed_lang);
        if !((impossible(&t, typed_lang) || tm.costs(&t, false).1 >= PREFIX_TRI_COST)
            && !tm.has_prefix(&t, 0))
        {
            return None;
        }
        let starts_word = |l, o: &str| {
            let om = self.model(l);
            o != typed && letters(o, l).is_some_and(|o| om.has_prefix(&o, om.top_prefix))
        };
        let mut sw = cands.iter().filter(|&&(l, o)| starts_word(l, o));
        let &(first, _) = sw.next()?;
        if sw.next().is_none() {
            // Another active layout of its script may be the one meant (`прив` in RU and UK, or
            // `gkfnys` read as a UK word for RU text): only a layout the context names, else wait
            // for the word to end.
            let script = first.script();
            let rival = typed_lang.script() == script
                || cands
                    .iter()
                    .any(|&(l, _)| l != first && l.script() == script);
            let named = ctx.prev == Some(first) || ctx.recent[script as usize] == Some(first);
            return (!rival || named).then_some(first);
        }
        ctx.prev
            .filter(|&p| cands.iter().any(|&(l, o)| l == p && starts_word(l, o)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::KeyMap;
    use Decision::*;
    use Lang::*;
    use std::sync::LazyLock;

    static D: LazyLock<Detector> = LazyLock::new(|| Detector::embedded(Lang::ALL));

    struct NoEv;
    impl Evidence for NoEv {}

    /// Exception set, learned words (count LEARNED_K) and P(lang | app) for the other layout.
    #[derive(Default)]
    struct Ev {
        exc: Vec<&'static str>,
        learned: Vec<(&'static str, Lang)>,
        prior: Option<(Lang, f32)>,
    }
    impl Evidence for Ev {
        fn is_exception(&self, w: &str) -> bool {
            self.exc.contains(&w)
        }
        fn learned(&self, w: &str, l: Lang) -> u32 {
            // Each listing adds LEARNED_K.
            self.learned.iter().filter(|&&x| x == (w, l)).count() as u32 * LEARNED_K
        }
        fn app_prior(&self, _app: &str, l: Lang) -> f32 {
            match self.prior {
                Some((pl, p)) if pl == l => p,
                Some((_, p)) => 1.0 - p,
                None => 0.5,
            }
        }
    }

    fn flip(l: Lang) -> Lang {
        if l == En { Ru } else { En }
    }

    fn pre(typed: &str, lang: Lang, other: &str, ev: &dyn Evidence) -> bool {
        D.decide_prefix(typed, lang, &[(flip(lang), other)], ev, Ctx::default())
            .is_some()
    }

    fn d(typed: &str, lang: Lang, other: &str) -> Decision {
        D.decide_pair(typed, lang, other, flip(lang), &NoEv, "", Ctx::default())
    }

    #[test]
    fn wrong_layout_switches_right_layout_keeps() {
        assert_eq!(d("ghbdtn", En, "привет"), Switch);
        assert_eq!(d("Ghbdtn", En, "Привет"), Switch);
        assert_eq!(d("руддщ", Ru, "hello"), Switch);
        assert_eq!(d("hello", En, "руддщ"), Keep);
        assert_eq!(d("привет", Ru, "ghbdtn"), Keep);
    }

    #[test]
    fn digit_keeps() {
        assert_eq!(d("ntcn1", En, "тест1"), Keep);
    }

    #[test]
    fn previous_word_in_the_other_language_lowers_the_margin() {
        let prev = |l| Ctx {
            prev: Some(l),
            ..Ctx::default()
        };
        let pair = |ctx| D.decide_pair("луфы", Ru, "keas", En, &NoEv, "", ctx);
        // Kept, a near miss.
        assert_eq!(pair(Ctx::default()), Hint);
        assert_eq!(pair(prev(En)), Switch);
        assert_eq!(pair(prev(Ru)), Hint);
        let hint = |t, o| D.hint(t, Ru, &[(En, o)], &NoEv, "", Ctx::default());
        assert_eq!(hint("луфы", "keas"), Some(En));
        assert_eq!(hint("привет", "ghbdtn"), None);
    }

    #[test]
    fn a_word_with_a_typo_switches_only_from_the_wrong_layout() {
        let km = KeyMap::us_russian();
        let mut det = Detector::embedded(Lang::ALL);
        det.set_keymap(km.clone());
        let pair = |w: &str, l: Lang, typed_in: Lang| {
            let (t, o) = (km.convert(w, l, typed_in), km.convert(w, l, flip(typed_in)));
            det.decide_pair(&t, typed_in, &o, flip(typed_in), &NoEv, "", Ctx::default())
        };
        // Trigrams alone keep these: an extra letter, swapped letters, an adjacent key (`o` -> `p`
        // with the apostrophe the dictionary does not store, `о` -> `л`).
        for (w, l) in [
            ("helllo", En),
            ("thnaks", En),
            ("dpn't", En),
            ("хорлшо", Ru),
        ] {
            assert!(D.model(l).count(w).is_none(), "{w} is a word");
            assert_eq!(pair(w, l, flip(l)), Switch, "{w} typed wrong");
            assert_eq!(pair(w, l, l), Keep, "{w} typed right");
        }
    }

    #[test]
    fn a_right_word_missing_from_the_dictionary_keeps() {
        let km = KeyMap::us_russian();
        let mut det = Detector::embedded(Lang::ALL);
        det.set_keymap(km.clone());
        // `Ijque` and `Княут` (`кнут`) are a typo away from subtitle junk and rare words.
        for (w, l) in [
            ("Шойгу", Ru),
            ("Ryzen", En),
            ("hexyl", En),
            ("lyrate", En),
            ("enregister", En),
            ("acerb", En),
            ("дучшее", Ru),
            ("cntrolled", En),
        ] {
            let o = km.convert(w, l, flip(l));
            for prev in [None, Some(flip(l))] {
                let ctx = Ctx {
                    prev,
                    ..Ctx::default()
                };
                assert_eq!(
                    det.decide(w, l, &[(flip(l), &o)], &NoEv, "", ctx),
                    None,
                    "{w}"
                );
            }
        }
    }

    #[test]
    fn retro_fixes_only_a_short_form_that_is_no_word() {
        let retro = |t, tl, r, rl| D.retro(t, tl, r, rl, &NoEv);
        assert!(retro("z", En, "я", Ru) && retro(",s", En, "бы", Ru));
        // Punctuation only, or a frequent enough dictionary word of its own language.
        assert!(!retro("'", En, "э", Ru) && !retro(";", En, "ж", Ru));
        assert!(!retro("ем", Ru, "tv", En) && !retro("dj", En, "во", Ru));
        assert!(!retro("рук", Ru, "her", En) && !retro("лун", Ru, "key", En));
    }

    #[test]
    fn latin_camel_case_keeps() {
        assert_eq!(d("ghbDtn", En, "приВет"), Keep);
        assert!(pre("ghbd", En, "прив", &NoEv) && !pre("gHbd", En, "пРив", &NoEv));
        // Cyrillic camel case is an identifier typed in the wrong layout.
        assert_eq!(d("гыуУааусе", Ru, "useEffect"), Switch);
    }

    #[test]
    fn single_letter_keeps() {
        assert_eq!(d("f", En, "а"), Keep);
        assert_eq!(d(";", En, "ж"), Keep);
    }

    #[test]
    fn punctuation_only_keeps() {
        for (typed, other) in [
            ("''", "ээ"),
            ("\"\"", "ЭЭ"),
            ("'''", "эээ"),
            ("\"\"\"", "ЭЭЭ"),
            ("\"'", "Ээ"),
            ("\"{", "ЭХ"),
        ] {
            assert_eq!(d(typed, En, other), Keep, "{typed}");
        }
        assert!(!pre("''''", En, "ээээ", &NoEv));
    }

    #[test]
    fn one_typed_letter_follows_the_longer_reading() {
        // `[f`: one EN letter, but both keys are Russian letters; "ха" is not a top-100 word.
        assert_eq!(d("[f", En, "ха"), Keep);
        assert_eq!(d("'nj", En, "это"), Switch);
    }

    #[test]
    fn exception_and_learned_typed_keep() {
        let ev = Ev {
            exc: vec!["ghbdtn"],
            ..Ev::default()
        };
        assert_eq!(
            D.decide_pair("Ghbdtn", En, "Привет", flip(En), &ev, "", Ctx::default()),
            Keep
        );
        let ev = Ev {
            learned: vec![("ghbdtn", En)],
            ..Ev::default()
        };
        assert_eq!(
            D.decide_pair("ghbdtn", En, "привет", flip(En), &ev, "", Ctx::default()),
            Keep
        );
    }

    #[test]
    fn learned_other_switches() {
        // Over a top typed word, one learning (K) is not enough unless typed in caps (`МЫ` -> `VS`).
        let once = Ev {
            learned: vec![("руддщ", Ru)],
            ..Ev::default()
        };
        let twice = Ev {
            learned: vec![("руддщ", Ru); 2],
            ..Ev::default()
        };
        for (typed, other, ev, want) in [
            ("hello", "руддщ", &once, Keep),
            ("HELLO", "РУДДЩ", &once, Switch),
            ("hello", "руддщ", &twice, Switch),
        ] {
            let d = D.decide_pair(typed, En, other, flip(En), ev, "", Ctx::default());
            assert_eq!(d, want, "{typed}");
        }
    }

    #[test]
    fn dict_lookup_falls_back_to_yo_as_ye() {
        // Only "привет" is in the dictionary, "привёт" is not.
        assert_eq!(D.score("привёт", Ru), D.score("привет", Ru));
        assert!(D.score("привет", Ru) > D.score("пркшщв", Ru));
    }

    #[test]
    fn frequent_words_score_higher() {
        assert!(D.score("привет", Ru) > D.score("прив", Ru));
        assert!(D.score("hello", En) > D.score("herb", En));
    }

    #[test]
    fn strips_outer_non_letters() {
        assert_eq!(D.score(";tyf", En), D.score("tyf", En));
        assert_eq!(D.score("«привет»", Ru), D.score("привет", Ru));
        assert_eq!(D.score("'.,", En), f32::NEG_INFINITY);
    }

    #[test]
    fn inner_non_letters_are_implausible() {
        assert_eq!(D.score("j,sxyj", En), f32::NEG_INFINITY);
        assert_eq!(D.score("ghb[jlb", En), f32::NEG_INFINITY);
        assert!(D.score("don't", En) > f32::NEG_INFINITY);
        assert!(D.score("кто-то", Ru) > f32::NEG_INFINITY);
    }

    #[test]
    fn impossible_patterns() {
        assert_eq!(D.score("ьпрк", Ru), f32::NEG_INFINITY);
        assert_eq!(D.score("ыва", Ru), f32::NEG_INFINITY);
        assert_eq!(D.score("ооокс", Ru), f32::NEG_INFINITY);
        assert_eq!(D.score("bcdfgh", En), f32::NEG_INFINITY);
        // Dictionary words are never impossible.
        assert!(D.score("ммм", Ru) > f32::NEG_INFINITY);
        assert!(D.score("rhythm", En) > f32::NEG_INFINITY);
    }

    #[test]
    fn length_two_needs_top_word() {
        assert_eq!(d("ok", En, "щл"), Keep);
        assert_eq!(d("щл", Ru, "ok"), Switch);
        // "ns" (292) and "lf" (18 264) are English dictionary words, but far rarer than "ты", "да".
        assert_eq!(d("ns", En, "ты"), Switch);
        assert_eq!(d("lf", En, "да"), Switch);
        assert_eq!(d("ye", En, "ну"), Switch);
        // "вк" is 800 times rarer than "dr", but "dr" is not among the very top words.
        assert_eq!(d("вк", Ru, "dr"), Keep);
        assert_eq!(d("no", En, "тщ"), Keep);
    }

    #[test]
    fn keeps_dictionary_word_unless_other_is_far_more_frequent() {
        // "руки" is ten times more frequent, but "herb" is a word.
        assert_eq!(d("herb", En, "руки"), Keep);
        assert_eq!(d("here", En, "руку"), Keep);
        // "here" is 32 times more frequent than "руку" (per 10^9 tokens): still not enough.
        assert_eq!(d("руку", Ru, "here"), Keep);
        assert_eq!(d("рук", Ru, "her"), Keep);
        assert_eq!(d("лун", Ru, "key"), Keep);
        // Subtitle junk entries lose to a word FREQ_RATIO times more frequent.
        for (typed, other) in [
            ("dct", "все"),
            ("ult", "где"),
            ("dfc", "вас"),
            ("ktn", "лет"),
            ("ldf", "два"),
        ] {
            assert_eq!(d(typed, En, other), Switch, "{typed}");
        }
        assert_eq!(d("рун", Ru, "hey"), Switch);
        // 326x once normalized (Task 31B): a known miss.
        assert_eq!(d("ину", Ru, "bye"), Keep);
    }

    #[test]
    fn exceptions_beat_frequency() {
        let ev = Ev {
            exc: vec!["dct", "lf"],
            ..Ev::default()
        };
        assert_eq!(
            D.decide_pair("dct", En, "все", flip(En), &ev, "", Ctx::default()),
            Keep
        );
        assert_eq!(
            D.decide_pair("lf", En, "да", flip(En), &ev, "", Ctx::default()),
            Keep
        );
    }

    #[test]
    fn stray_punctuation_counts_against_its_reading() {
        // "'nj" strips to the dictionary word "nj", but "это" explains every key.
        assert_eq!(d("'nj", En, "это"), Switch);
        assert_eq!(d("dct[", En, "всех"), Switch);
        assert_eq!(d(";tyf", En, "жена"), Switch);
        assert_eq!(d("hello,", En, "руддщб"), Keep);
        assert_eq!(d("ok.", En, "щлю"), Keep);
        // A dictionary word in brackets and quotes yields only to a dictionary word.
        assert_eq!(d("[\"derive\"]", En, "хЭвукшмуЭъ"), Keep);
    }

    #[test]
    fn short_dotted_abbreviations_need_dictionary_word() {
        assert_eq!(d("a.m.", En, "фюью"), Keep);
        assert_eq!(d("e.g.", En, "уюпю"), Keep);
        // Longer words with punctuation inside still switch to a plausible non-dictionary word.
        assert_eq!(d("cf,kt", En, "сабле"), Switch);
    }

    #[test]
    fn implausible_other_never_wins() {
        assert_eq!(d("google.com", En, "пщщпдуюсщь"), Keep);
        assert_eq!(d("next.js", En, "тучеюоы"), Keep);
    }

    #[test]
    fn app_prior_shifts_margin() {
        let to_ru = |p| Ev {
            prior: Some((Ru, p)),
            ..Ev::default()
        };
        assert!(margin(&to_ru(0.9), "", Ru) < margin(&NoEv, "", Ru));
        assert!(margin(&to_ru(0.1), "", Ru) > margin(&NoEv, "", Ru));
        // Prior never overrides a clear case.
        assert_eq!(
            D.decide_pair(
                "hello",
                En,
                "руддщ",
                flip(En),
                &to_ru(1.0),
                "",
                Ctx::default()
            ),
            Keep
        );
        assert_eq!(
            D.decide_pair(
                "ghbdtn",
                En,
                "привет",
                flip(En),
                &to_ru(0.0),
                "",
                Ctx::default()
            ),
            Switch
        );
    }

    #[test]
    fn prefix_switches_only_on_garbage() {
        let p = |t, l, o| pre(t, l, o, &NoEv);
        assert!(p("ghbd", En, "прив"));
        assert!(p("Ghbdt", En, "Приве"));
        assert!(p("руддщ", Ru, "hello"));
        assert!(!p("ghb", En, "при")); // "ghb" is an English word
        assert!(!p("hel", En, "рук"));
        assert!(!p("gh", En, "пр"));
        assert!(!p("tld", En, "едв")); // shorter than PREFIX_MIN
        assert!(!p("ghbd1", En, "прив1"));
        let ev = Ev {
            exc: vec!["ghbd"],
            ..Ev::default()
        };
        assert!(!pre("ghbd", En, "прив", &ev));
    }

    #[test]
    fn strict_app_needs_a_wider_margin() {
        let strict = Ctx {
            strict: true,
            ..Ctx::default()
        };
        let pair = |t, tl, o, ctx| D.decide_pair(t, tl, o, flip(tl), &NoEv, "", ctx);
        assert_eq!(pair("ghbdtn", En, "привет", strict), Switch);
        // A narrow win switches only outside a strict app.
        assert_eq!(pair("ште", Ru, "int", Ctx::default()), Switch);
        assert_eq!(pair("ште", Ru, "int", strict), Hint);
    }

    #[test]
    fn strict_app_never_switches_early() {
        let p = |prev| {
            let ctx = Ctx {
                prev,
                ..Ctx::default()
            };
            D.decide_prefix("цуул", Ru, &[(En, "week")], &NoEv, ctx)
        };
        // The previous word's language does not lower the garbage bar: after a manual switch
        // or an undo the user wants the new layout.
        assert_eq!(p(None), None);
        assert_eq!(p(Some(En)), None);
        assert_eq!(
            D.decide_prefix(
                "ghbd",
                En,
                &[(Ru, "прив")],
                &NoEv,
                Ctx {
                    strict: true,
                    ..Ctx::default()
                }
            ),
            None
        );
    }

    #[test]
    fn same_text_goes_to_the_auto_partner_and_context_picks_the_layout() {
        let km = KeyMap::en_ru_xx();
        let det = Detector::embedded(&[En, Ru, Xx]);
        let (ru, xx) = (km.convert("ghbdtn", En, Ru), km.convert("ghbdtn", En, Xx));
        assert_eq!((ru.as_str(), xx.as_str()), ("привет", "привет"));
        let cands = [(Ru, ru.as_str()), (Xx, xx.as_str())];
        let decide = |prev, recent| {
            det.decide(
                "ghbdtn",
                En,
                &cands,
                &NoEv,
                "",
                Ctx {
                    prev,
                    recent: [None, recent],
                    ..Ctx::default()
                },
            )
        };
        // XX is hotkey only next to EN: RU reads the same text, so RU whatever the context.
        for (prev, recent) in [
            (None, None),
            (Some(En), None),
            (None, Some(Xx)),
            (Some(Xx), Some(Xx)),
        ] {
            assert_eq!(decide(prev, recent), Some(Ru));
        }
        let prefix = |prev| {
            det.decide_prefix(
                "ghbd",
                En,
                &[(Ru, "прив"), (Xx, "прив")],
                &NoEv,
                Ctx {
                    prev,
                    ..Ctx::default()
                },
            )
        };
        assert_eq!(prefix(None), None);
        assert_eq!(prefix(Some(Xx)), Some(Xx));
        assert_eq!(det.best_reading(&cands), Some(Ru));
    }

    #[test]
    fn dictionary_word_whose_letters_read_as_punctuation_keeps() {
        let km = KeyMap::mac(&[En, Ru, De, Pl]);
        for (w, to, r) in [
            ("беру", En, ",the"),
            ("бег", Pl, ",tu"),
            ("бюя", Pl, ",.z"),
            ("бук", De, ",er"),
            ("жжёшь", Pl, ";;\\im"),
        ] {
            assert_eq!(km.convert(w, Ru, to), r);
            assert_eq!(
                D.decide_pair(w, Ru, r, to, &NoEv, "", Ctx::default()),
                Keep,
                "{w}"
            );
        }
    }

    #[test]
    fn reading_equal_to_typed_is_no_candidate() {
        let km = KeyMap::en_ru_xx();
        let det = Detector::embedded(&[En, Ru, Xx]);
        let (en, xx) = (km.convert("руддщ", Ru, En), km.convert("руддщ", Ru, Xx));
        assert_eq!(xx, "руддщ");
        let cands = [(En, en.as_str()), (Xx, xx.as_str())];
        assert_eq!(
            det.decide("руддщ", Ru, &cands, &NoEv, "", Ctx::default()),
            Some(En)
        );
        assert_eq!(
            det.decide(
                "hello",
                En,
                &[(Ru, "руддщ"), (Xx, "руддщ")],
                &NoEv,
                "",
                Ctx::default()
            ),
            None
        );
    }
}
