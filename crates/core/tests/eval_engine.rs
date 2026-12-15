//! Sentence-level engine eval: whole sentences typed key by key through `Engine::on_key`.
//! Data: `tests/data/sentences-{en,ru}.txt` (Tatoeba, `build-models gen-sentences`), hand-written
//! `mixed.txt` and `tokens.txt`. Scenarios and metrics: `docs/eval.md`.
//! Run with `cargo test --release -p tabswitcher-core --test eval_engine -- --nocapture` for the table.
use std::collections::BTreeMap;
use std::time::Instant;
use tabswitcher_core::detect::Detector;
use tabswitcher_core::engine::{Action, Engine, KeyInput};
use tabswitcher_core::io::PairStats;
use tabswitcher_core::layout::{KeyMap, Lang};
use tabswitcher_core::learn::{UserData, text_words};
use tabswitcher_core::settings::Settings;
use tabswitcher_core::store::Data;

const APP: &str = "com.eval";
const SPACE: u16 = 49;
/// Probability that the user switches by hand before a word of the other language (`mixed`).
const MANUAL_SWITCH: f64 = 0.7;
/// Share of words (3+ letters) given one typo (`typo`).
const TYPO_RATE: f64 = 0.03;
/// Recall baseline (docs/eval.md, after the Task 25-26 review): (scenario, slice, recall). Bar:
/// at most 0.005 below it. `start_right` has no wrong words; it is held by its broken counts.
const BASELINE: [(&str, &str, f64); 11] = [
    ("start_wrong", "ALL", 0.9339),
    ("start_wrong", "len1-2", 0.9238),
    ("start_wrong", "len>=3", 0.9786),
    ("start_wrong", "tokens", 0.5623),
    ("mixed", "ALL", 0.8667),
    ("mixed", "len1-2", 0.5000),
    ("mixed", "len>=3", 0.9714),
    ("typo", "ALL", 0.9612),
    ("typo", "len1-2", 0.9211),
    ("typo", "len>=3", 0.9801),
    ("typo", "typo", 0.8095),
];
/// Broken words allowed on any slice of `typo`: typos in the right layout that switch to junk
/// (13 from Task 18; 12 since the Task 25-26 review, `I'v` now reads as `iv`). Every other
/// scenario must break none.
const TYPO_BROKEN: u32 = 12;
/// Letter rows of the ISO keyboard as macOS key codes, for adjacent-key typos.
const ROWS: [&[u16]; 3] = [
    &[12, 13, 14, 15, 17, 16, 32, 34, 31, 35, 33, 30],
    &[0, 1, 2, 3, 5, 4, 38, 40, 37, 41, 39],
    &[6, 7, 8, 9, 11, 45, 46, 43, 47],
];

/// splitmix64, same as `tools/build-models`: deterministic across Rust versions.
fn next(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

fn chance(state: &mut u64, p: f64) -> bool {
    (next(state) >> 11) as f64 / (1u64 << 53) as f64 <= p
}

/// The engine with a fake OS around it: a text field and the current input source.
struct Sim {
    screen: String,
    layout: Lang,
    engine: Engine,
    km: KeyMap,
    /// Frontmost app (its profile applies).
    app: &'static str,
    /// Duration of every `on_key` call, ns, and whether the key was Space (a word boundary).
    times: Vec<(u32, bool)>,
    /// The last key got `Action::Hint`.
    hinted: bool,
}

impl Sim {
    /// Fresh install: default settings and exception lists, learning off so results do not
    /// depend on the order of the data.
    fn new() -> Sim {
        Sim::with(false, "", 0.0)
    }

    /// `text`: taught with "learn from my text" first (Task 30). `shift`: a fixed adaptive margin
    /// shift on both pairs (Task 28), with learning on.
    fn with(learning: bool, text: &str, shift: f32) -> Sim {
        let settings = Settings {
            learning,
            hint: true,
            ..Settings::default()
        };
        let data = Data {
            settings: settings.clone(),
            exceptions: include_str!("../../../assets/defaults/exceptions-en.txt")
                .lines()
                .chain(include_str!("../../../assets/defaults/exceptions-ru.txt").lines())
                .map(String::from)
                .collect(),
            autoreplace: Vec::new(),
            learned: Vec::new(),
            app_prior: Vec::new(),
            stats: [(Lang::En, Lang::Ru), (Lang::Ru, Lang::En)]
                .into_iter()
                .filter(|_| shift != 0.0)
                .map(|(a, b)| {
                    let p = PairStats {
                        shift,
                        ..PairStats::default()
                    };
                    (a, b, p)
                })
                .collect(),
            warnings: Vec::new(),
        };
        let mut user = Box::new(UserData::from_data(&data, &[Lang::En, Lang::Ru]));
        let (words, mut r) =
            text_words(text, &KeyMap::us_russian(), &Detector::embedded(Lang::ALL));
        user.learn_words(words, &mut r);
        if !text.is_empty() {
            println!("learned_text: {r:?}");
        }
        Sim {
            screen: String::new(),
            layout: Lang::En,
            engine: Engine::new(
                KeyMap::us_russian(),
                Detector::embedded(Lang::ALL),
                settings,
                user,
            ),
            km: KeyMap::us_russian(),
            app: APP,
            times: Vec::new(),
            hinted: false,
        }
    }

    /// New text field (the engine forgets everything, as on a focus change).
    fn start(&mut self, layout: Lang) {
        self.engine.on_reset();
        self.screen.clear();
        self.layout = layout;
    }

    fn press(&mut self, keycode: u16, shift: bool) {
        let k = KeyInput {
            keycode,
            shift,
            ..KeyInput::default()
        };
        let t = Instant::now();
        let a = self.engine.on_key(k, self.layout, self.app);
        self.times
            .push((t.elapsed().as_nanos() as u32, keycode == SPACE));
        let repost = match a {
            Action::None => true,
            Action::Hint(_) => {
                self.hinted = true;
                true
            }
            Action::Replace { repost, .. } => {
                self.apply(a);
                repost
            }
        };
        if repost {
            let c = if keycode == SPACE {
                ' '
            } else {
                self.km.char_for(self.layout, keycode, shift).unwrap()
            };
            self.screen.push(c);
        }
    }

    /// Presses the key that types `c` in layout `lang`, whatever the current layout.
    fn typ(&mut self, c: char, lang: Lang) {
        if c == ' ' {
            return self.press(SPACE, false);
        }
        let (k, shift) = self
            .km
            .key_for(lang, c)
            .unwrap_or_else(|| panic!("{c:?} is not on a {lang:?} key"));
        self.press(k, shift);
    }

    /// The convert-last hotkey (undo right after an auto switch).
    fn convert(&mut self) {
        let a = self.engine.on_convert_last(self.layout);
        self.apply(a);
    }

    fn apply(&mut self, a: Action) {
        if let Action::Replace {
            delete,
            insert,
            switch_to,
            ..
        } = a
        {
            for _ in 0..delete {
                self.screen
                    .pop()
                    .expect("delete past the start of the field");
            }
            self.screen.push_str(&insert);
            if let Some(l) = switch_to {
                self.layout = l;
            }
        }
    }
}

struct Word {
    text: String,
    lang: Lang,
    slice: &'static str,
    typo: bool,
}

/// What happened to one intended word.
struct Typed {
    /// Typing started in a layout other than the word's language, where its keys give other
    /// text (`42`, `-` are the same in both layouts: never wrong).
    wrong: bool,
    /// Keys pressed in the wrong layout.
    late: usize,
    /// The Space after it got a low-confidence hint.
    hint: bool,
    shown: String,
}

/// Types `words` separated by spaces plus a final space; before a word whose language differs
/// from the previous word's, the user switches by hand with probability `manual`.
fn type_sentence(
    sim: &mut Sim,
    words: &[Word],
    start: Lang,
    manual: f64,
    rng: &mut u64,
) -> Vec<Typed> {
    sim.start(start);
    let mut out = Vec::new();
    for (i, w) in words.iter().enumerate() {
        if i > 0 && w.lang != words[i - 1].lang && chance(rng, manual) {
            sim.layout = w.lang;
        }
        let wrong =
            sim.layout != w.lang && sim.km.convert(&w.text, w.lang, other(w.lang)) != w.text;
        let mut late = 0;
        sim.hinted = false;
        for c in w.text.chars() {
            late += (sim.layout != w.lang) as usize;
            sim.typ(c, w.lang);
        }
        sim.press(SPACE, false);
        out.push(Typed {
            wrong,
            late,
            hint: sim.hinted,
            shown: String::new(),
        });
    }
    let shown: Vec<&str> = sim.screen.split(' ').collect();
    assert_eq!(
        shown.len(),
        words.len() + 1,
        "spaces changed: {}",
        sim.screen
    );
    for (t, s) in out.iter_mut().zip(shown) {
        t.shown = s.to_string();
    }
    out
}

/// One typo in a word of 3+ letters: a letter replaced by the letter of an adjacent key in the
/// same row, or dropped.
fn typo(w: &str, lang: Lang, km: &KeyMap, rng: &mut u64) -> Option<String> {
    let mut cs: Vec<char> = w.chars().collect();
    let letters: Vec<usize> = (0..cs.len()).filter(|&i| cs[i].is_alphabetic()).collect();
    if letters.len() < 3 {
        return None;
    }
    let i = letters[(next(rng) % letters.len() as u64) as usize];
    let (k, shift) = km.key_for(lang, cs[i])?;
    let row = ROWS.iter().find(|r| r.contains(&k));
    let near: Vec<char> = row
        .map(|r| {
            let p = r.iter().position(|&x| x == k).unwrap();
            [p.wrapping_sub(1), p + 1]
                .into_iter()
                .filter_map(|q| km.char_for(lang, *r.get(q)?, shift))
                .filter(|c| c.is_alphabetic())
                .collect()
        })
        .unwrap_or_default();
    if next(rng).is_multiple_of(2) || near.is_empty() {
        cs.remove(i);
    } else {
        cs[i] = near[(next(rng) % near.len() as u64) as usize];
    }
    Some(cs.into_iter().collect())
}

fn lang(code: &str) -> Lang {
    Lang::from_code(code).unwrap_or_else(|| panic!("unknown language {code}"))
}

/// The eval pairs EN with RU.
fn other(l: Lang) -> Lang {
    if l == Lang::En { Lang::Ru } else { Lang::En }
}

fn len_slice(w: &str) -> &'static str {
    if w.chars().filter(|c| c.is_alphabetic()).count() <= 2 {
        "len1-2"
    } else {
        "len>=3"
    }
}

fn plain(text: &str, l: Lang, slice: Option<&'static str>) -> Vec<Word> {
    text.split(' ')
        .map(|w| Word {
            text: w.to_string(),
            lang: l,
            slice: slice.unwrap_or_else(|| len_slice(w)),
            typo: false,
        })
        .collect()
}

/// Sentences of `sentences-{en,ru}.txt` (`id<TAB>text`).
fn sentences() -> Vec<Vec<Word>> {
    let en = include_str!("data/sentences-en.txt");
    let ru = include_str!("data/sentences-ru.txt");
    [(en, Lang::En), (ru, Lang::Ru)]
        .into_iter()
        .flat_map(|(t, l)| {
            t.lines()
                .map(move |s| plain(s.split_once('\t').unwrap().1, l, None))
        })
        .collect()
}

/// Lines of `tokens.txt`, typed in the EN layout.
fn tokens() -> Vec<Vec<Word>> {
    include_str!("data/tokens.txt")
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| plain(l, Lang::En, Some("tokens")))
        .collect()
}

/// Lines of `mixed.txt`: `word/lang` separated by spaces.
fn mixed() -> Vec<Vec<Word>> {
    include_str!("data/mixed.txt")
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| {
            l.split(' ')
                .map(|w| {
                    let (text, code) = w.rsplit_once('/').unwrap_or_else(|| panic!("{l}"));
                    Word {
                        text: text.to_string(),
                        lang: lang(code),
                        slice: len_slice(text),
                        typo: false,
                    }
                })
                .collect()
        })
        .collect()
}

#[derive(Default)]
struct Tally {
    words: u32,
    wrong: u32,
    fixed: u32,
    broken: u32,
    late: u32,
    hints: u32,
    /// Hints on words typed in the wrong layout and missed.
    hints_right: u32,
}

impl Tally {
    fn add(&mut self, w: &Word, t: &Typed) {
        let ok = t.shown == w.text;
        self.words += 1;
        self.wrong += t.wrong as u32;
        self.fixed += (t.wrong && ok) as u32;
        self.broken += (!t.wrong && !ok) as u32;
        if t.wrong && ok {
            self.late += t.late as u32;
        }
        self.hints += t.hint as u32;
        self.hints_right += (t.hint && t.wrong && !ok) as u32;
    }

    fn precision(&self) -> f64 {
        ratio(self.fixed, self.fixed + self.broken)
    }

    fn recall(&self) -> f64 {
        ratio(self.fixed, self.wrong)
    }
}

fn ratio(a: u32, b: u32) -> f64 {
    if b == 0 { 1.0 } else { a as f64 / b as f64 }
}

/// Per slice (`ALL`, length slices, `tokens`, `typo`), plus examples of broken and missed words.
struct Report {
    slices: BTreeMap<&'static str, Tally>,
    broken: Vec<String>,
    missed: Vec<String>,
    p99_us: f64,
    /// p99 of Space alone: the word-boundary decision, typo tolerance included.
    space_p99_us: f64,
}

/// `start`: start layout for a sentence given its first word's language.
fn run(
    sim: &mut Sim,
    data: &[Vec<Word>],
    mut start: impl FnMut(Lang, &mut u64) -> Lang,
    manual: f64,
    seed: u64,
) -> Report {
    let mut rng = seed;
    let mut r = Report {
        slices: BTreeMap::new(),
        broken: Vec::new(),
        missed: Vec::new(),
        p99_us: 0.0,
        space_p99_us: 0.0,
    };
    sim.times.clear();
    for words in data {
        let first = start(words[0].lang, &mut rng);
        let typed = type_sentence(sim, words, first, manual, &mut rng);
        for (w, t) in words.iter().zip(&typed) {
            for s in ["ALL", w.slice].into_iter().chain(w.typo.then_some("typo")) {
                r.slices.entry(s).or_default().add(w, t);
            }
            if t.shown != w.text {
                let line = format!("{:?} {} -> {}", w.lang, w.text, t.shown);
                if t.wrong {
                    &mut r.missed
                } else {
                    &mut r.broken
                }
                .push(line);
            }
        }
    }
    let p99 = |mut t: Vec<u32>| {
        t.sort_unstable();
        t[t.len() * 99 / 100] as f64 / 1000.0
    };
    r.p99_us = p99(sim.times.iter().map(|t| t.0).collect());
    r.space_p99_us = p99(sim.times.iter().filter(|t| t.1).map(|t| t.0).collect());
    r
}

/// Task 28: learning on, the user undoes every broken word and converts every missed one
/// right after its Space. (broken, missed) per pass over `data`, the same each pass.
fn adaptive(data: &[Vec<Word>], passes: usize) -> (Vec<(u32, u32)>, Sim) {
    let mut sim = Sim::with(true, "", 0.0);
    let mut out = Vec::new();
    for _ in 0..passes {
        let mut rng = 3;
        let (mut broken, mut missed) = (0, 0);
        for words in data {
            sim.start(words[0].lang);
            for (i, w) in words.iter().enumerate() {
                if i > 0 && w.lang != words[i - 1].lang && chance(&mut rng, MANUAL_SWITCH) {
                    sim.layout = w.lang;
                }
                let wrong = sim.layout != w.lang
                    && sim.km.convert(&w.text, w.lang, other(w.lang)) != w.text;
                w.text.chars().for_each(|c| sim.typ(c, w.lang));
                sim.press(SPACE, false);
                let shown = sim.screen.trim_end_matches(' ').rsplit(' ').next();
                if shown != Some(w.text.as_str()) {
                    *if wrong { &mut missed } else { &mut broken } += 1;
                    sim.convert();
                }
            }
        }
        out.push((broken, missed));
    }
    (out, sim)
}

#[test]
fn eval_engine() {
    let t0 = Instant::now();
    let mut sim = Sim::new();
    let km = KeyMap::us_russian();
    let mut base = sentences();
    base.extend(tokens());
    let mut with_typos = sentences();
    let mut rng = 0x7AB5_7790;
    for w in with_typos.iter_mut().flatten() {
        if chance(&mut rng, TYPO_RATE)
            && let Some(t) = typo(&w.text, w.lang, &km, &mut rng)
        {
            w.text = t;
            w.typo = true;
        }
    }
    // Task 27: a code editor (built-in strict profile) on tokens and mixed text, both starts.
    let mut code = tokens();
    code.extend(mixed());
    sim.app = "com.microsoft.VSCode";
    let strict = run(
        &mut sim,
        &code,
        |l, rng| if chance(rng, 0.5) { other(l) } else { l },
        MANUAL_SWITCH,
        5,
    );
    sim.app = APP;
    // Task 30: the user's text is the sentence corpus plus `mixed`, once: only words it has
    // twice are learned.
    let text: Vec<String> = sentences()
        .into_iter()
        .chain(mixed())
        .flatten()
        .map(|w| w.text)
        .collect();
    let mut taught = Sim::with(false, &text.join(" "), 0.0);
    // Task 28: the lowest adaptive shift on both pairs; mixed text adds the context bonus.
    let mut shifted = Sim::with(true, "", -0.3);
    let mut right = sentences();
    right.extend(tokens());
    right.extend(mixed());
    let scenarios = [
        ("strict", strict),
        ("start_right", run(&mut sim, &base, |l, _| l, 0.0, 1)),
        ("start_wrong", run(&mut sim, &base, |l, _| other(l), 0.0, 2)),
        ("mixed", run(&mut sim, &mixed(), |l, _| l, MANUAL_SWITCH, 3)),
        // Task 30: words learned from text.
        (
            "learned_text",
            run(&mut taught, &mixed(), |l, _| l, MANUAL_SWITCH, 3),
        ),
        (
            "shift_min",
            run(&mut shifted, &right, |l, _| l, MANUAL_SWITCH, 6),
        ),
        (
            "typo",
            run(
                &mut sim,
                &with_typos,
                |l, rng| if chance(rng, 0.5) { other(l) } else { l },
                0.0,
                4,
            ),
        ),
    ];

    println!(
        "{:<12} {:<7} {:>6} {:>6} {:>6} {:>6} {:>6} {:>9} {:>7} {:>10} {:>6} {:>14}",
        "scenario",
        "slice",
        "words",
        "wrong",
        "fixed",
        "missed",
        "broken",
        "precision",
        "recall",
        "chars_late",
        "hints",
        "hint_precision"
    );
    for (name, r) in &scenarios {
        for (slice, t) in &r.slices {
            println!(
                "{name:<12} {slice:<7} {:>6} {:>6} {:>6} {:>6} {:>6} {:>9.4} {:>7.4} {:>10.2} {:>6} {:>14.4}",
                t.words,
                t.wrong,
                t.fixed,
                t.wrong - t.fixed,
                t.broken,
                t.precision(),
                t.recall(),
                t.late as f64 / t.fixed.max(1) as f64,
                t.hints,
                ratio(t.hints_right, t.hints),
            );
        }
    }
    for (name, r) in &scenarios {
        println!(
            "{name}: on_key p99 {:.2} µs, Space (word boundary) p99 {:.2} µs",
            r.p99_us, r.space_p99_us
        );
    }
    for (name, r) in &scenarios {
        println!("{name}: broken ({}):", r.broken.len());
        for b in r.broken.iter().take(40) {
            println!("  {b}");
        }
        println!("{name}: missed ({}), first 20:", r.missed.len());
        for m in r.missed.iter().take(20) {
            println!("  {m}");
        }
    }
    let (passes, learned) = adaptive(&mixed(), 5);
    for (i, (b, m)) in passes.iter().enumerate() {
        println!("adaptive pass {}: broken {b}, missed {m}", i + 1);
    }
    let shift = [(Lang::En, Lang::Ru), (Lang::Ru, Lang::En)]
        .map(|(a, b)| learned.engine.user().margin_adj(a, b));
    println!(
        "adaptive shift en->ru {:+.2}, ru->en {:+.2}",
        shift[0], shift[1]
    );
    println!("total {:.1} s", t0.elapsed().as_secs_f64());

    // Baseline values are rounded to 4 places: allow half a unit of the last place.
    for (name, slice, r) in BASELINE {
        let tr = scenarios.iter().find(|s| s.0 == name).unwrap().1.slices[slice].recall();
        assert!(
            tr >= r - 0.005 - 5e-5,
            "{name} {slice}: recall {tr:.4} < {r} - 0.005"
        );
    }
    // Precision as broken counts: text the user typed right must survive (Global Constraints:
    // `broken = 0` on tokens; the Task 18 baseline broke 3).
    for (name, r) in &scenarios {
        let max = if *name == "typo" { TYPO_BROKEN } else { 0 };
        for (slice, t) in &r.slices {
            assert!(t.broken <= max, "{name} {slice}: {} broken", t.broken);
        }
    }
    // Task 28: no pass breaks text, corrections teach, the shift stays in bounds. Here it does not
    // move: only misses the detector judged count (3+ letters), about 2 of 80 corrections a pass,
    // under MISS_HIGH. Its floor is `shift_min` above.
    let (first, last) = (passes[0], passes[passes.len() - 1]);
    assert!(
        passes.iter().all(|p| p.0 == 0) && last.1 < first.1,
        "{passes:?}"
    );
    assert!(shift.iter().all(|s| s.abs() <= 0.3 + 1e-6), "{shift:?}");
}

mod sim {
    use super::*;

    fn word(text: &str, lang: Lang) -> Word {
        Word {
            text: text.into(),
            lang,
            slice: "len>=3",
            typo: false,
        }
    }

    fn keys(s: &mut Sim, text: &str, lang: Lang) {
        text.chars().for_each(|c| s.typ(c, lang));
    }

    #[test]
    fn replace_on_boundary_switches_layout() {
        let mut s = Sim::new();
        s.start(Lang::En);
        keys(&mut s, "мир", Lang::Ru);
        assert_eq!(s.screen, "vbh");
        keys(&mut s, " ", Lang::Ru);
        assert_eq!((s.screen.as_str(), s.layout), ("мир ", Lang::Ru));
        // The next word is typed in the new layout straight away.
        keys(&mut s, "да", Lang::Ru);
        assert_eq!(s.screen, "мир да");
    }

    #[test]
    fn early_switch_reposts_the_key() {
        let mut s = Sim::new();
        s.start(Lang::En);
        keys(&mut s, "прив", Lang::Ru);
        // `ghbd` switches on its 4th key, which is re-posted in the Russian layout.
        assert_eq!((s.screen.as_str(), s.layout), ("прив", Lang::Ru));
        keys(&mut s, "ет ", Lang::Ru);
        assert_eq!(s.screen, "привет ");
    }

    #[test]
    fn convert_undoes_the_switch() {
        let mut s = Sim::new();
        s.start(Lang::En);
        keys(&mut s, "мир ", Lang::Ru);
        s.convert();
        assert_eq!((s.screen.as_str(), s.layout), ("vbh ", Lang::En));
    }

    #[test]
    fn retro_fix_and_its_undo() {
        let mut s = Sim::new();
        s.start(Lang::En);
        keys(&mut s, "я привет ", Lang::Ru);
        assert_eq!((s.screen.as_str(), s.layout), ("я привет ", Lang::Ru));
        s.convert();
        assert_eq!((s.screen.as_str(), s.layout), ("z ghbdtn ", Lang::En));
    }

    #[test]
    fn sentence_scoring() {
        let mut s = Sim::new();
        let words = [word("привет", Lang::Ru), word("мир", Lang::Ru)];
        let t = type_sentence(&mut s, &words, Lang::En, 0.0, &mut 0);
        assert!(t[0].wrong && !t[1].wrong);
        assert_eq!(
            (t[0].shown.as_str(), t[1].shown.as_str()),
            ("привет", "мир")
        );
        assert_eq!((t[0].late, t[1].late), (4, 0));
        // Manual switch before a word of the other language.
        let words = [word("hello", Lang::En), word("мир", Lang::Ru)];
        let t = type_sentence(&mut s, &words, Lang::En, 1.0, &mut 0);
        assert!(!t[0].wrong && !t[1].wrong);
        assert_eq!(s.screen, "hello мир ");
    }

    #[test]
    fn typo_hits_one_letter() {
        let km = KeyMap::us_russian();
        let mut rng = 5;
        for _ in 0..50 {
            let t = typo("Привет", Lang::Ru, &km, &mut rng).unwrap();
            let diff = "Привет"
                .chars()
                .zip(t.chars())
                .filter(|(a, b)| a != b)
                .count();
            assert!(
                t.chars().count() == 5 || (t.chars().count() == 6 && diff == 1),
                "{t}"
            );
            assert!(t.chars().all(char::is_alphabetic));
        }
        assert_eq!(typo("да", Lang::Ru, &km, &mut rng), None);
    }
}
