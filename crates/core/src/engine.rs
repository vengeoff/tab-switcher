use crate::detect::{Ctx, Detector, Evidence, PairMode, clean, pair_mode};
use crate::layout::{KeyMap, Lang, MAX_LANGS, Script};
use crate::settings::Settings;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyInput {
    pub keycode: u16,
    pub shift: bool,
    pub caps: bool,
    pub cmd: bool,
    pub ctrl: bool,
    pub opt: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    /// Delete `delete` chars before the caret, type `insert`, switch layout if `switch_to`,
    /// then (if `repost`) re-post the triggering key event so it is produced in the new layout.
    Replace {
        delete: usize,
        insert: String,
        switch_to: Option<Lang>,
        repost: bool,
    },
    /// Low-confidence hint (Task 29): the finished word was kept, but it may be in the wrong
    /// layout; `Lang` is the other one. The text is not changed: the key goes through.
    Hint(Lang),
}

/// A correction counted for the adaptive thresholds (Task 28).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stat {
    /// An automatic switch.
    Switch,
    /// An automatic switch undone right away.
    Undo,
    /// A kept word converted by hand.
    Manual,
}

/// Learning hooks; implemented by learn::UserData in Task 7.
pub trait LearnSink {
    fn undo(&mut self, typed_lower: &str, lang: Lang);
    fn manual(&mut self, word_lower: &str, lang: Lang);
    fn accepted(&mut self, word_lower: &str, lang: Lang, app: &str);
    /// Lookup is case-insensitive: the engine passes the typed text as-is, so implementers
    /// must lowercase `word` before matching against the (lowercase) stored keys.
    fn autoreplace(&self, word: &str) -> Option<String>;
    /// One correction of the layout pair `from` -> `to`.
    fn count(&mut self, _from: Lang, _to: Lang, _s: Stat) {}
}

pub trait UserState: Evidence + LearnSink + Send {}
impl<T: Evidence + LearnSink + Send> UserState for T {}

const BACKSPACE: u16 = 51;
/// Escape, arrows, Home, End, PageUp, PageDown, ForwardDelete.
const RESET_KEYS: [u16; 10] = [53, 123, 124, 125, 126, 115, 119, 116, 121, 117];

/// Boundary keys missing from the key map: Space, Tab, Return, keypad Enter.
fn whitespace(keycode: u16) -> Option<char> {
    match keycode {
        49 => Some(' '),
        48 => Some('\t'),
        36 | 76 => Some('\n'),
        _ => None,
    }
}

/// Non-letter chars that glue a token together (URLs, paths, e-mails, identifiers): no switch
/// at them, and none until the next Space, Tab or Return. A key glues only when every active
/// layout types one of them: EN `@ & ^ $` are RU `" . , ;`, sentence punctuation that ends a
/// word typed in the wrong layout (`ghbdtn^` is `привет,`).
const GLUE: [char; 16] = [
    '@', '/', '\\', '_', '=', '&', '#', '%', '+', '*', '~', '|', '<', '>', '^', '$',
];

/// Inside a token only a switch to Latin is allowed: URLs, paths and identifiers are Latin, so
/// `реезыЖ/` (`https:/` typed in RU) is still fixed while `.github/` is never touched.
fn token_ok(glue: usize, to: Lang) -> bool {
    glue == 0 || to.script() == Script::Latin
}

/// Retro fix (Task 24): at most this many chars in the word before a switched one.
const RETRO_MAX: usize = 3;
const SPACE: Key = (49, false, false, false);

/// `w` becomes `before`, a space and `w`: one word for the replace, undo and convert.
fn prepend(w: &mut Word, before: &Word) {
    w.keys
        .splice(0..0, before.keys.iter().copied().chain([SPACE]));
    w.typed.insert(0, ' ');
    w.typed.insert_str(0, &before.typed);
}

/// Shorter words do not set the context: kept in the wrong layout more often than not (`Ш` is `I`).
const CTX_MIN: usize = 3;

/// A finished word (its learn form) sets the context.
fn sets_ctx(form: &str) -> bool {
    form.chars().count() >= CTX_MIN
}

fn ctx(prev: Option<Lang>, recent: [Option<Lang>; 2], strict: bool) -> Ctx {
    Ctx {
        prev,
        strict,
        recent,
    }
}

/// A key as pressed: (keycode, shift, caps lock, Option/AltGr).
type Key = (u16, bool, bool, bool);

/// Char a key types in `lang`; on macOS letters are uppercase with Shift or Caps Lock.
fn key_char(km: &KeyMap, lang: Lang, (code, shift, caps, opt): Key) -> Option<char> {
    let at = |s| {
        if opt {
            km.alt_char_for(lang, code, s)
        } else {
            km.char_for(lang, code, s)
        }
    };
    let c = at(shift)?;
    if caps && !shift && c.is_alphabetic() {
        at(true)
    } else {
        Some(c)
    }
}

/// A word on screen: its `keys`, shown as `typed` in layout `lang`.
struct Word {
    keys: Vec<Key>,
    typed: String,
    lang: Lang,
    /// Already switched (auto or by hand): no further auto switch for this word.
    switched: bool,
    /// The detector judged it at its boundary (auto switch on in the app, 3+ letters, not glued):
    /// only then is a hand convert a miss for the adaptive margin (Task 28).
    judged: bool,
}

impl Word {
    fn new() -> Word {
        Word {
            keys: Vec::new(),
            typed: String::new(),
            lang: Lang::En,
            switched: false,
            judged: false,
        }
    }

    fn is_empty(&self) -> bool {
        self.typed.is_empty()
    }

    /// Empties the word, keeping its buffers.
    fn clear(&mut self) {
        self.keys.clear();
        self.typed.clear();
        self.switched = false;
        self.judged = false;
    }

    fn len(&self) -> usize {
        self.typed.chars().count()
    }

    /// The same keys in layout `to`; a key `to` does not map keeps its char.
    fn reading(&self, km: &KeyMap, to: Lang, out: &mut String) {
        out.clear();
        out.extend(
            self.keys
                .iter()
                .zip(self.typed.chars())
                .map(|(&k, c)| key_char(km, to, k).unwrap_or(c)),
        );
    }

    /// The word is now shown in layout `to`.
    fn flip(&mut self, km: &KeyMap, to: Lang) {
        let mut s = String::with_capacity(self.typed.len());
        self.reading(km, to, &mut s);
        self.typed = s;
        self.lang = to;
    }
}

/// Fills `readings` (one per active layout) with `w` read in every layout but its own.
fn fill(km: &KeyMap, w: &Word, readings: &mut [(Lang, String)]) {
    for (l, s) in readings.iter_mut() {
        if *l == w.lang {
            s.clear();
        } else {
            w.reading(km, *l, s);
        }
    }
}

/// The filled `readings` of `w` as `Detector` candidates, on the stack: `&c[..n]`.
fn cands<'a>(w: &Word, readings: &'a [(Lang, String)]) -> ([(Lang, &'a str); MAX_LANGS], usize) {
    let mut c = [(Lang::En, ""); MAX_LANGS];
    let mut n = 0;
    for (l, s) in readings.iter().filter(|r| r.0 != w.lang) {
        c[n] = (*l, s.as_str());
        n += 1;
    }
    (c, n)
}

/// A `ManualOnly` partner's reading competes in `decide` but never wins: hotkey only.
fn auto(from: Lang, to: Lang) -> bool {
    pair_mode(from, to) == PairMode::Auto
}

/// Lowercase form for learning (outer punctuation stripped); None unless it is a letters-only word.
fn learn_form(w: &str, lang: Lang) -> Option<String> {
    // A retro-fixed pair (`я пришёл`) teaches only its last word.
    let w = w.rsplit(' ').next().unwrap_or(w);
    let (c, ok) = clean(w, lang);
    (ok && !c.is_empty() && !w.chars().any(char::is_numeric)).then_some(c)
}

/// `ПРивет` -> `Привет`; at least 2 lowercase letters after, so `IDs`, `PCs` stay; no digits (`OAuth2`).
fn two_capitals(w: &str) -> Option<String> {
    let mut it = w.chars();
    let (a, b) = (it.next()?, it.next()?);
    let rest = it.as_str();
    (a.is_uppercase()
        && b.is_uppercase()
        && rest.chars().filter(|c| c.is_lowercase()).count() >= 2
        && !rest.chars().any(|c| c.is_uppercase() || c.is_numeric()))
    .then(|| format!("{a}{}{rest}", b.to_lowercase()))
}

pub struct Engine {
    keymap: KeyMap,
    detector: Detector,
    settings: Settings,
    user: Box<dyn UserState>,
    /// Word being typed; empty between words.
    cur: Word,
    /// Last completed word (empty if none) and the boundary chars typed after it, for on_convert_last.
    prev: Word,
    tail: String,
    /// Right after an auto switch, until the next key: the layout the word was typed in and,
    /// for a boundary switch, the boundary char in that layout.
    undo: Option<(Lang, Option<char>)>,
    /// Right after on_convert_last, until the next key: pressing it again cycles the layouts.
    cycle: bool,
    /// Last completed word (learn form, lang, app); accepted at the next word boundary or reset.
    pending: Option<(String, Lang, String)>,
    /// Keys since the last Space, Tab or Return, true for a GLUE key; backspace pops one. Inside
    /// a token (a GLUE key among them) no auto switch.
    token: Vec<bool>,
    /// GLUE keys in `token`, so the check per key is O(1).
    glue: usize,
    /// Language of the last finished letter word in this field (kept, switched or converted):
    /// a prior for the next one. Survives Return, cleared by on_reset.
    ctx: Option<Lang>,
    /// Layout of each `Script` typed in last (`Ctx::recent`); survives on_reset.
    recent: [Option<Lang>; 2],
    /// Scratch buffers, one per active layout: the word read in that layout.
    readings: Vec<(Lang, String)>,
}

/// The event tap runs on its own thread.
const _: () = {
    const fn send<T: Send>() {}
    send::<Engine>()
};

impl Engine {
    pub fn new(
        keymap: KeyMap,
        mut detector: Detector,
        settings: Settings,
        user: Box<dyn UserState>,
    ) -> Engine {
        debug_assert!(keymap.langs().len() >= 2, "fewer than two layouts");
        debug_assert!(
            keymap.langs().iter().all(|&l| detector.covers(l)),
            "no model for a layout"
        );
        detector.set_keymap(keymap.clone());
        let readings = keymap.langs().iter().map(|&l| (l, String::new())).collect();
        Engine {
            keymap,
            detector,
            settings,
            user,
            cur: Word::new(),
            prev: Word::new(),
            tail: String::new(),
            undo: None,
            cycle: false,
            pending: None,
            token: Vec::new(),
            glue: 0,
            ctx: None,
            recent: [None; 2],
            readings,
        }
    }

    pub fn set_settings(&mut self, s: Settings) {
        let pause =
            s.enabled != self.settings.enabled || s.excluded_apps != self.settings.excluded_apps;
        self.settings = s;
        if pause {
            self.on_reset();
        }
    }

    /// Handles one key-down. Contract with the caller (Task 8):
    /// - `layout` is the current input source. Right after an action with `switch_to`, it must
    ///   already equal that layout: update the cached layout synchronously when scheduling the switch.
    /// - Events the caller posts to carry out an action are not fed back here.
    pub fn on_key(&mut self, k: KeyInput, layout: Lang, app: &str) -> Action {
        if !self.settings.enabled || self.excluded(app) {
            // Keys reach the screen unseen, so nothing typed before can be trusted.
            self.on_reset();
            return Action::None;
        }
        self.undo = None;
        self.cycle = false;
        // Option/AltGr typing a letter of the layout (Polish ą…ż) is typing; else a shortcut.
        let alt_letter = k.opt
            && self
                .keymap
                .alt_char_for(layout, k.keycode, false)
                .is_some_and(|c| layout.is_letter(c));
        if k.cmd || k.ctrl || (k.opt && !alt_letter) || RESET_KEYS.contains(&k.keycode) {
            self.on_reset();
            return Action::None;
        }
        if k.keycode == BACKSPACE {
            if self.token.pop() == Some(true) {
                self.glue -= 1;
            }
            if self.cur.typed.pop().is_some() {
                self.cur.keys.pop();
            } else {
                self.prev.clear();
            }
            return Action::None;
        }
        // Layout switched by hand mid-word: the word on screen is mixed.
        if !self.cur.is_empty() && layout != self.cur.lang {
            self.on_reset();
        }
        let key = (k.keycode, k.shift, k.caps, k.opt);
        let (here, letter) = match whitespace(k.keycode) {
            Some(c) => (c, false),
            None => match key_char(&self.keymap, layout, key) {
                // A letter in any layout belongs to the word.
                Some(c) => (
                    c,
                    self.keymap
                        .langs()
                        .iter()
                        .any(|&l| key_char(&self.keymap, l, key).is_some_and(char::is_alphabetic)),
                ),
                None => {
                    self.on_reset();
                    return Action::None;
                }
            },
        };
        if letter || here.is_numeric() || (!self.cur.is_empty() && matches!(here, '\'' | '-')) {
            self.token.push(false);
            self.push(here, key, layout, app)
        } else {
            // A letter in no layout here: `/` in `src/main.rs` glues, `,` (RU `б`) never gets here.
            let glue = self
                .keymap
                .langs()
                .iter()
                .all(|&l| key_char(&self.keymap, l, key).is_some_and(|c| GLUE.contains(&c)));
            self.token.push(glue);
            self.glue += glue as usize;
            let a = self.boundary(here, key, app);
            if whitespace(k.keycode).is_some() {
                self.token.clear();
                self.glue = 0;
            }
            a
        }
    }

    /// Forgets the current and previous word. The caller (Task 8) calls it on mouse clicks,
    /// focus and app changes, and after the selection hotkeys (convert selection, transliterate,
    /// toggle case).
    pub fn on_reset(&mut self) {
        self.flush_pending();
        self.cur.clear();
        self.prev.clear();
        self.undo = None;
        self.cycle = false;
        self.token.clear();
        self.glue = 0;
        self.ctx = None;
    }

    /// A password field turned out to have focus: like `on_reset`, but the word waiting to be
    /// learned is dropped, since it may be part of the password.
    pub fn on_secure(&mut self) {
        self.pending = None;
        self.on_reset();
    }

    /// Converts the current word (or the previous one with its tail): right after an auto
    /// switch back to the layout it was typed in, else to the best other reading; pressed
    /// again right after, to the next layout in turn.
    pub fn on_convert_last(&mut self, layout: Lang) -> Action {
        if !self.settings.enabled {
            return Action::None;
        }
        // An auto switch the user already reverted by hand is not undone again.
        let undo = self.undo.take().filter(|&(lang, _)| layout != lang);
        let cycle = std::mem::take(&mut self.cycle);
        // Undo targets the same word: cur after an early switch, prev after a boundary switch.
        // An undone early switch leaves the word in cur; once finished it is reported to
        // `accepted()` like any kept word (the user kept it in the original layout).
        let (w, mut tail) = if !self.cur.is_empty() {
            (&mut self.cur, None)
        } else if !self.prev.is_empty() {
            (&mut self.prev, Some(&mut self.tail))
        } else {
            return Action::None;
        };
        let langs = self.keymap.langs();
        let to = match undo {
            Some((l, _)) => l,
            None if cycle => {
                let i = langs.iter().position(|&l| l == w.lang).unwrap_or(0);
                langs[(i + 1) % langs.len()]
            }
            None => {
                fill(&self.keymap, w, &mut self.readings);
                let (c, n) = cands(w, &self.readings);
                // A reading identical to the screen (same-script layouts) would change nothing.
                let (mut d, mut k) = (c, 0);
                for &x in c[..n].iter().filter(|x| x.1 != w.typed) {
                    d[k] = x;
                    k += 1;
                }
                match self
                    .detector
                    .best_reading(if k > 0 { &d[..k] } else { &c[..n] })
                {
                    Some(l) => l,
                    None => return Action::None,
                }
            }
        };
        let delete = w.len() + tail.as_ref().map_or(0, |t| t.chars().count());
        match undo {
            Some((l, _)) => self.user.count(l, w.lang, Stat::Undo),
            None if !cycle && !w.switched && w.judged => self.user.count(w.lang, to, Stat::Manual),
            None => {}
        }
        w.flip(&self.keymap, to);
        w.switched = true;
        if let (Some(t), Some((_, Some(b)))) = (tail.as_mut(), undo) {
            t.clear();
            t.push(b);
        }
        let form = learn_form(&w.typed, w.lang);
        if let Some(t) = &form {
            if undo.is_some() {
                self.user.undo(t, w.lang);
            } else {
                self.user.manual(t, w.lang);
            }
        }
        let mut insert = w.typed.clone();
        if let Some(t) = tail {
            insert.push_str(t);
            self.pending = None;
            if form.is_some_and(|f| sets_ctx(&f)) {
                self.ctx = Some(w.lang);
            }
        }
        self.cycle = true;
        Action::Replace {
            delete,
            insert,
            switch_to: Some(w.lang),
            repost: false,
        }
    }

    /// Retro fix (Task 24): `before`, kept as typed in `lang` and followed by one space, switches
    /// along with the next word, switched to `to`, when its reading there is a top word.
    fn retro(&self, before: &Word, one_space: bool, lang: Lang, to: Lang) -> bool {
        if !one_space
            || before.is_empty()
            || before.switched
            || before.lang != lang
            || before.len() > RETRO_MAX
        {
            return false;
        }
        let mut r = String::with_capacity(RETRO_MAX * 4);
        before.reading(&self.keymap, to, &mut r);
        self.detector
            .retro(&before.typed, lang, &r, to, &*self.user)
    }

    /// The user data the engine learns into and reads from.
    pub fn user(&self) -> &dyn UserState {
        &*self.user
    }

    /// Per-event delay for the synthetic events of an action in `app`.
    pub fn key_delay_us(&self, app: &str) -> u32 {
        self.settings
            .profile(app)
            .key_delay_us
            .unwrap_or(self.settings.key_delay_us)
    }

    fn excluded(&self, app: &str) -> bool {
        self.settings.excluded_apps.iter().any(|a| a == app)
    }

    fn flush_pending(&mut self) {
        if let Some((w, lang, app)) = self.pending.take() {
            self.user.accepted(&w, lang, &app);
        }
    }

    fn push(&mut self, here: char, key: Key, layout: Lang, app: &str) -> Action {
        if self.cur.is_empty() {
            self.cur.clear();
            self.cur.lang = layout;
            self.recent[layout.script() as usize] = Some(layout);
        }
        self.cur.keys.push(key);
        self.cur.typed.push(here);
        let s = &self.settings;
        let p = s.profile(app);
        let early = if s.auto_switch
            && !p.manual_only
            && p.early_switch.unwrap_or(s.early_switch)
            && !self.cur.switched
            && self.cur.len() > 3
        {
            fill(&self.keymap, &self.cur, &mut self.readings);
            let (c, n) = cands(&self.cur, &self.readings);
            self.detector
                .decide_prefix(
                    &self.cur.typed,
                    self.cur.lang,
                    &c[..n],
                    &*self.user,
                    ctx(self.ctx, self.recent, p.strict),
                )
                .filter(|&l| token_ok(self.glue, l) && auto(self.cur.lang, l))
        } else {
            None
        };
        let Some(to) = early else {
            return Action::None;
        };
        if self.retro(&self.prev, self.tail == " ", self.cur.lang, to) {
            prepend(&mut self.cur, &self.prev);
            self.prev.clear();
            self.tail.clear();
            self.pending = None;
        }
        self.undo = Some((self.cur.lang, None));
        self.user.count(self.cur.lang, to, Stat::Switch);
        self.cur.flip(&self.keymap, to);
        self.cur.switched = true;
        // The triggering key is re-posted, so it is not part of the insert.
        let mut insert = self.cur.typed.clone();
        insert.pop();
        Action::Replace {
            delete: self.cur.len() - 1,
            insert,
            switch_to: Some(to),
            repost: true,
        }
    }

    fn boundary(&mut self, here: char, key: Key, app: &str) -> Action {
        // Tab and Return may have moved focus or sent the text: never convert or undo across them.
        let line_break = matches!(here, '\t' | '\n');
        if self.cur.is_empty() {
            if line_break {
                self.prev.clear();
            } else if !self.prev.is_empty() {
                self.tail.push(here);
            }
            return Action::None;
        }
        // The finished word becomes prev. The old prev, now in cur with `tail` after it, may join
        // a retro fix; then its buffers serve the next word.
        std::mem::swap(&mut self.cur, &mut self.prev);
        let one_space = self.tail == " ";
        self.tail.clear();
        let w = &mut self.prev;
        fill(&self.keymap, w, &mut self.readings);
        let ar = self.user.autoreplace(&w.typed).or_else(|| {
            self.readings
                .iter()
                .filter(|r| r.0 != w.lang)
                .find_map(|r| self.user.autoreplace(&r.1))
        });
        let replace = |delete, insert, switch_to| Action::Replace {
            delete,
            insert,
            switch_to,
            repost: true,
        };
        if let Some(r) = ar {
            let delete = w.len();
            w.clear();
            self.cur.clear();
            self.flush_pending();
            return replace(delete, r, None);
        }
        let p = self.settings.profile(app);
        let judge = self.settings.auto_switch && !p.manual_only && !w.switched;
        w.judged = judge && w.len() >= 3 && self.glue == 0;
        let to = if judge {
            let (c, n) = cands(w, &self.readings);
            self.detector
                .decide(
                    &w.typed,
                    w.lang,
                    &c[..n],
                    &*self.user,
                    app,
                    ctx(self.ctx, self.recent, p.strict),
                )
                .filter(|&l| token_ok(self.glue, l) && auto(w.lang, l))
        } else {
            None
        };
        // Reported only now: a retro fix takes the previous word back.
        if to.is_some_and(|to| self.retro(&self.cur, one_space, self.prev.lang, to)) {
            prepend(&mut self.prev, &self.cur);
            self.pending = None;
        } else {
            self.flush_pending();
        }
        self.cur.clear();
        let w = &mut self.prev;
        let delete = w.len();
        let (tail, action) = if let Some(to) = to {
            self.undo = Some((w.lang, Some(here)));
            self.user.count(w.lang, to, Stat::Switch);
            w.flip(&self.keymap, to);
            w.switched = true;
            let there = whitespace(key.0)
                .or_else(|| key_char(&self.keymap, to, key))
                .unwrap_or(here);
            (there, replace(delete, w.typed.clone(), Some(to)))
        } else if let Some(f) =
            two_capitals(&w.typed).filter(|_| self.settings.fix_two_capitals && self.glue == 0)
        {
            // The keys that type the fixed case, so a later convert keeps it.
            for (k, c) in w.keys.iter_mut().zip(f.chars()) {
                if let Some((code, shift)) = self.keymap.key_for(w.lang, c) {
                    *k = (code, shift, false, false);
                }
            }
            w.typed.clone_from(&f);
            (here, replace(delete, f, None))
        } else if self.settings.hint && !w.switched && self.glue == 0 {
            let (c, n) = cands(w, &self.readings);
            let hint = self
                .detector
                .hint(
                    &w.typed,
                    w.lang,
                    &c[..n],
                    &*self.user,
                    app,
                    ctx(self.ctx, self.recent, p.strict),
                )
                .filter(|&l| auto(w.lang, l));
            (here, hint.map_or(Action::None, Action::Hint))
        } else {
            (here, Action::None)
        };
        self.tail.push(tail);
        self.pending = learn_form(&w.typed, w.lang).map(|t| (t, w.lang, app.to_string()));
        if self.pending.as_ref().is_some_and(|p| sets_ctx(&p.0)) {
            self.ctx = Some(w.lang);
        }
        if line_break {
            self.prev.clear();
            self.undo = None;
        }
        action
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::LEARNED_K;
    use Lang::*;
    use std::sync::{Arc, Mutex};

    const APP: &str = "com.test";

    #[derive(Default)]
    struct Stub {
        exc: Vec<&'static str>,
        learned: Vec<(&'static str, Lang)>,
        ar: Vec<(&'static str, &'static str)>,
        log: Arc<Mutex<Vec<String>>>,
        /// `count` calls, apart from `log`.
        counts: Arc<Mutex<Vec<(Lang, Lang, Stat)>>>,
    }

    impl Evidence for Stub {
        fn is_exception(&self, w: &str) -> bool {
            self.exc.contains(&w)
        }
        fn is_exception_prefix(&self, p: &str) -> bool {
            self.exc.iter().any(|e| e.starts_with(p))
        }
        fn learned(&self, w: &str, l: Lang) -> u32 {
            if self.learned.contains(&(w, l)) {
                LEARNED_K
            } else {
                0
            }
        }
    }

    impl LearnSink for Stub {
        fn undo(&mut self, w: &str, l: Lang) {
            self.log.lock().unwrap().push(format!("undo:{w}:{l:?}"));
        }
        fn manual(&mut self, w: &str, l: Lang) {
            self.log.lock().unwrap().push(format!("manual:{w}:{l:?}"));
        }
        fn accepted(&mut self, w: &str, l: Lang, app: &str) {
            self.log
                .lock()
                .unwrap()
                .push(format!("accepted:{w}:{l:?}:{app}"));
        }
        fn autoreplace(&self, w: &str) -> Option<String> {
            self.ar
                .iter()
                .find(|(f, _)| *f == w)
                .map(|(_, t)| t.to_string())
        }
        fn count(&mut self, from: Lang, to: Lang, s: Stat) {
            self.counts.lock().unwrap().push((from, to, s));
        }
    }

    /// Engine plus a fake mac layer: tracks the layout across switches.
    struct Sim {
        e: Engine,
        km: KeyMap,
        layout: Lang,
        log: Arc<Mutex<Vec<String>>>,
    }

    impl Sim {
        fn new(f: impl FnOnce(&mut Settings), stub: Stub) -> Sim {
            let mut s = Settings::default();
            f(&mut s);
            let log = stub.log.clone();
            let e = Engine::new(
                KeyMap::us_russian(),
                Detector::embedded(Lang::ALL),
                s,
                Box::new(stub),
            );
            Sim {
                e,
                km: KeyMap::us_russian(),
                layout: En,
                log,
            }
        }

        fn plain() -> Sim {
            Sim::new(|s| s.early_switch = false, Stub::default())
        }

        fn key(&self, c: char, from: Lang) -> KeyInput {
            let (keycode, shift) = match c {
                ' ' => (49, false),
                '\n' => (36, false),
                '\t' => (48, false),
                _ => self.km.key_for(from, c).unwrap(),
            };
            KeyInput {
                keycode,
                shift,
                ..KeyInput::default()
            }
        }

        fn press(&mut self, k: KeyInput) -> Action {
            let a = self.e.on_key(k, self.layout, APP);
            self.follow(&a);
            a
        }

        /// Presses the keys that type `s` in layout `from` (the current layout may differ).
        fn typ(&mut self, s: &str, from: Lang) -> Vec<Action> {
            s.chars().map(|c| self.press(self.key(c, from))).collect()
        }

        fn convert(&mut self) -> Action {
            let a = self.e.on_convert_last(self.layout);
            self.follow(&a);
            a
        }

        fn follow(&mut self, a: &Action) {
            if let Action::Replace {
                switch_to: Some(l), ..
            } = a
            {
                self.layout = *l;
            }
        }

        fn calls(&self) -> Vec<String> {
            self.log.lock().unwrap().clone()
        }
    }

    fn rep(delete: usize, insert: &str, switch_to: Option<Lang>, repost: bool) -> Action {
        Action::Replace {
            delete,
            insert: insert.into(),
            switch_to,
            repost,
        }
    }

    fn none(n: usize) -> Vec<Action> {
        vec![Action::None; n]
    }

    fn with_last(mut v: Vec<Action>, a: Action) -> Vec<Action> {
        *v.last_mut().unwrap() = a;
        v
    }

    #[test]
    fn option_letters_join_the_word() {
        let mut e = Engine::new(
            KeyMap::mac(&[Ru, Pl]),
            Detector::embedded(&[Ru, Pl]),
            Settings::default(),
            Box::new(Stub::default()),
        );
        let k = |keycode, opt| KeyInput {
            keycode,
            opt,
            ..KeyInput::default()
        };
        // "żaba" on Polish Pro: Option+Z, A, B, A.
        for key in [k(6, true), k(0, false), k(11, false), k(0, false)] {
            assert_eq!(e.on_key(key, Pl, APP), Action::None);
        }
        assert_eq!(
            e.on_convert_last(Pl),
            Action::Replace {
                delete: 4,
                insert: "żфиф".into(),
                switch_to: Some(Ru),
                repost: false,
            }
        );
        // Option+2 types no letter: a shortcut, the word is gone.
        e.on_key(k(19, true), Pl, APP);
        assert_eq!(e.on_convert_last(Pl), Action::None);
    }

    #[test]
    fn manual_only_pair_waits_for_the_hotkey() {
        let km = KeyMap::mac(&[Ru, Uk]);
        let det = Detector::embedded(&[Ru, Uk]);
        let c = [(Uk, "привіт")];
        // The detector alone would switch; RU/UK is `ManualOnly`.
        let ev = Stub::default();
        assert_eq!(
            det.decide("привыт", Ru, &c, &ev, APP, Ctx::default()),
            Some(Uk)
        );
        let mut e = Engine::new(
            km.clone(),
            det,
            Settings::default(),
            Box::new(Stub::default()),
        );
        for ch in "привыт ".chars() {
            let (keycode, shift) = km.key_for(Ru, ch).unwrap_or((49, false));
            let k = KeyInput {
                keycode,
                shift,
                ..KeyInput::default()
            };
            assert_eq!(e.on_key(k, Ru, APP), Action::None);
        }
        assert_eq!(e.on_convert_last(Ru), rep(7, "привіт ", Some(Uk), false));
    }

    #[test]
    fn wrong_layout_word_switches_on_space() {
        let mut s = Sim::plain();
        assert_eq!(
            s.typ("ghbdtn ", En),
            with_last(none(7), rep(6, "привет", Some(Ru), true))
        );
        assert_eq!(s.layout, Ru);
    }

    #[test]
    fn right_layout_word_keeps() {
        let mut s = Sim::plain();
        assert_eq!(s.typ("hello ", En), none(6));
        s.layout = Ru;
        assert_eq!(s.typ("привет ", Ru), none(7));
    }

    #[test]
    fn punctuation_key_is_a_boundary_and_reposted() {
        let mut s = Sim::plain();
        // `!` is shift+1 in both layouts.
        assert_eq!(
            s.typ("ghbdtn!", En),
            with_last(none(7), rep(6, "привет", Some(Ru), true))
        );
    }

    #[test]
    fn digits_stay_in_the_word() {
        let mut s = Sim::plain();
        assert_eq!(s.typ("ntcn1 ", En), none(6));
    }

    #[test]
    fn backspace_pops_one_key() {
        let mut s = Sim::plain();
        s.typ("ghbdtx", En);
        assert_eq!(
            s.press(KeyInput {
                keycode: 51,
                ..KeyInput::default()
            }),
            Action::None
        );
        assert_eq!(
            s.typ("n ", En),
            vec![Action::None, rep(6, "привет", Some(Ru), true)]
        );
    }

    #[test]
    fn reset_drops_the_word() {
        let mut s = Sim::plain();
        s.typ("ghbdtn", En);
        s.e.on_reset();
        assert_eq!(s.typ(" ", En), none(1));
        assert_eq!(s.convert(), Action::None);
        // A cmd shortcut resets too.
        s.typ("ghbdtn", En);
        let cmd_a = KeyInput {
            keycode: 0,
            cmd: true,
            ..KeyInput::default()
        };
        assert_eq!(s.press(cmd_a), Action::None);
        assert_eq!(s.typ(" ", En), none(1));
    }

    #[test]
    fn undo_restores_original_and_switches_back() {
        let mut s = Sim::plain();
        s.typ("ghbdtn ", En);
        assert_eq!(s.convert(), rep(7, "ghbdtn ", Some(En), false));
        assert_eq!(s.calls(), ["undo:ghbdtn:En"]);
        // Hotkey again: manual convert of the same word.
        assert_eq!(s.convert(), rep(7, "привет ", Some(Ru), false));
        assert_eq!(s.calls(), ["undo:ghbdtn:En", "manual:привет:Ru"]);
    }

    #[test]
    fn no_undo_after_another_key() {
        let mut s = Sim::plain();
        s.typ("ghbdtn ", En);
        s.typ(" ", En);
        // Second space: the switch is no longer undoable; the previous word is converted with its tail.
        assert_eq!(s.convert(), rep(8, "ghbdtn  ", Some(En), false));
        assert_eq!(s.calls(), ["manual:ghbdtn:En"]);
    }

    #[test]
    fn manual_convert_of_current_and_previous_word() {
        let mut s = Sim::plain();
        s.typ("hello", En);
        assert_eq!(s.convert(), rep(5, "руддщ", Some(Ru), false));
        assert_eq!(s.calls(), ["manual:руддщ:Ru"]);
        // Already converted by hand: no auto switch back at the boundary.
        assert_eq!(s.typ(" ", En), none(1));
        assert_eq!(s.convert(), rep(6, "hello ", Some(En), false));
        assert_eq!(s.calls(), ["manual:руддщ:Ru", "manual:hello:En"]);
    }

    #[test]
    fn accepted_reported_at_next_word_boundary() {
        let mut s = Sim::plain();
        s.typ("hello ", En);
        assert!(s.calls().is_empty());
        s.typ("world ", En);
        assert_eq!(s.calls(), [format!("accepted:hello:En:{APP}")]);
        // A word converted back is not accepted.
        s.convert();
        s.typ("ok ", En);
        assert_eq!(
            s.calls(),
            [format!("accepted:hello:En:{APP}"), "manual:цщкдв:Ru".into()]
        );
        // A password field found late: the pending "ok" is never learned.
        s.e.on_secure();
        s.e.on_reset();
        assert_eq!(s.calls().len(), 2);
    }

    #[test]
    fn auto_switched_word_accepted_in_final_form_unless_undone() {
        let mut s = Sim::plain();
        s.typ("ghbdtn ", En);
        assert!(s.calls().is_empty());
        s.typ("vbh ", En);
        assert_eq!(s.calls(), [format!("accepted:привет:Ru:{APP}")]);
        // Undone right after the switch: never accepted.
        let mut s = Sim::plain();
        s.typ("ghbdtn ", En);
        s.convert();
        s.typ("hello ", En);
        s.e.on_reset();
        assert_eq!(
            s.calls(),
            [
                "undo:ghbdtn:En".to_string(),
                format!("accepted:hello:En:{APP}")
            ]
        );
    }

    #[test]
    fn autoreplace_typed_then_converted() {
        let stub = Stub {
            ar: vec![("mfg", "manufacturing"), ("спс", "спасибо")],
            ..Stub::default()
        };
        let mut s = Sim::new(|_| {}, stub);
        assert_eq!(
            s.typ("mfg ", En),
            with_last(none(4), rep(3, "manufacturing", None, true))
        );
        assert_eq!(
            s.typ("cgc ", En),
            with_last(none(4), rep(3, "спасибо", None, true))
        );
    }

    #[test]
    fn two_capitals_fixed() {
        let mut s = Sim::plain();
        assert_eq!(
            s.typ("HEllo ", En),
            with_last(none(6), rep(5, "Hello", None, true))
        );
        s.layout = Ru;
        assert_eq!(
            s.typ("ПРивет ", Ru),
            with_last(none(7), rep(6, "Привет", None, true))
        );
        // Plural acronyms keep their case.
        let mut s = Sim::plain();
        assert_eq!(s.typ("IDs PCs ", En), none(8));
        let mut s = Sim::new(|s| s.fix_two_capitals = false, Stub::default());
        assert_eq!(s.typ("HEllo ", En), none(6));
    }

    #[test]
    fn caps_lock_with_shift_types_uppercase() {
        let mut s = Sim::plain();
        s.layout = Ru;
        // macOS: Caps Lock + Shift still gives uppercase, so this is `ПРИВЕТ`, left alone.
        let mut keys: Vec<KeyInput> = "ghbdtn "
            .chars()
            .map(|c| KeyInput {
                caps: true,
                ..s.key(c, En)
            })
            .collect();
        keys[0].shift = true;
        let acts: Vec<Action> = keys.into_iter().map(|k| s.press(k)).collect();
        assert_eq!(acts, none(7));
        assert_eq!(s.convert(), rep(7, "GHBDTN ", Some(En), false));
    }

    #[test]
    fn early_switch_mid_word() {
        let mut s = Sim::new(|_| {}, Stub::default());
        assert_eq!(
            s.typ("ghbd", En),
            with_last(none(4), rep(3, "при", Some(Ru), true))
        );
        assert_eq!(s.layout, Ru);
        // The word goes on in Russian; at the boundary it is a good Russian word.
        assert_eq!(s.typ("tn ", En), none(3));
        assert_eq!(s.convert(), rep(7, "ghbdtn ", Some(En), false));
    }

    #[test]
    fn early_switch_undo_continues_in_original_layout() {
        let mut s = Sim::new(|_| {}, Stub::default());
        s.typ("ghbd", En);
        assert_eq!(s.convert(), rep(4, "ghbd", Some(En), false));
        assert_eq!(s.calls(), ["undo:ghbd:En"]);
        // The rest of the word is not switched again.
        assert_eq!(s.typ("tn ", En), none(3));
    }

    #[test]
    fn no_early_switch_toward_an_exception() {
        let stub = Stub {
            exc: vec!["ghbdtn"],
            ..Stub::default()
        };
        let mut s = Sim::new(|_| {}, stub);
        assert_eq!(s.typ("ghbdtn ", En), none(7));
    }

    #[test]
    fn at_most_one_auto_switch_per_word() {
        // The English reading is learned, so the boundary alone would switch `привет` back.
        let stub = Stub {
            learned: vec![("ghbdtn", En)],
            ..Stub::default()
        };
        let mut s = Sim::new(|_| {}, stub);
        let mut want = none(7);
        want[3] = rep(3, "при", Some(Ru), true);
        assert_eq!(s.typ("ghbdtn ", En), want);
    }

    #[test]
    fn excluded_app_disables_the_engine() {
        let stub = Stub {
            ar: vec![("mfg", "manufacturing")],
            ..Stub::default()
        };
        let mut s = Sim::new(|s| s.excluded_apps = vec![APP.into()], stub);
        assert_eq!(s.typ("ghbdtn mfg HEllo ghbd ", En), none(22));
        assert!(s.calls().is_empty());
    }

    #[test]
    fn excluded_app_drops_state_typed_before() {
        let mut s = Sim::new(
            |s| {
                s.early_switch = false;
                s.excluded_apps = vec!["com.other".into()];
            },
            Stub::default(),
        );
        s.typ("ghb", En);
        let x = s.key('x', En);
        assert_eq!(s.e.on_key(x, En, "com.other"), Action::None);
        // Only the fresh word is converted, not the stale `ghb`.
        assert_eq!(s.typ("dtn", En), none(3));
        assert_eq!(s.convert(), rep(3, "вет", Some(Ru), false));
    }

    #[test]
    fn corrections_are_counted_per_pair() {
        let stub = Stub::default();
        let counts = stub.counts.clone();
        let mut s = Sim::new(|s| s.early_switch = false, stub);
        s.typ("ghbdtn ", En);
        s.convert();
        // Kept, converted by hand, then cycled back.
        s.typ("hello ", En);
        s.convert();
        s.convert();
        // Not judged by the detector, so no miss: 2 letters, auto switch off.
        s.typ("hi ", En);
        s.convert();
        s.e.set_settings(Settings {
            auto_switch: false,
            ..Settings::default()
        });
        s.typ("world ", En);
        s.convert();
        // Early switch.
        s.e.set_settings(Settings::default());
        s.layout = Ru;
        s.typ("руддщ", Ru);
        use Stat::*;
        assert_eq!(
            *counts.lock().unwrap(),
            [
                (En, Ru, Switch),
                (En, Ru, Undo),
                (En, Ru, Manual),
                (Ru, En, Switch)
            ]
        );
    }

    #[test]
    fn hint_on_a_near_miss_only_when_enabled() {
        for on in [false, true] {
            let mut s = Sim::new(|s| (s.early_switch, s.hint) = (false, on), Stub::default());
            s.layout = Ru;
            let want = if on { Action::Hint(En) } else { Action::None };
            assert_eq!(s.typ("луфы ", Ru), with_last(none(5), want));
            // A clear keep gets none.
            assert_eq!(s.typ("привет ", Ru), none(7));
        }
    }

    #[test]
    fn app_profiles() {
        use crate::settings::AppProfile;
        let profile = |p: AppProfile| {
            Sim::new(
                |s| {
                    s.apps.insert(APP.into(), p);
                    s.key_delay_us = 7;
                },
                Stub::default(),
            )
        };
        // Manual only: no switch at all, the hotkey still converts.
        let mut s = profile(AppProfile {
            manual_only: true,
            ..AppProfile::default()
        });
        assert_eq!(s.typ("ghbdtn ", En), none(7));
        assert_eq!(s.convert(), rep(7, "привет ", Some(Ru), false));
        // Early switch off for the app: the word switches at the boundary.
        let mut s = profile(AppProfile {
            early_switch: Some(false),
            key_delay_us: Some(3000),
            ..AppProfile::default()
        });
        assert_eq!(
            s.typ("ghbdtn ", En),
            with_last(none(7), rep(6, "привет", Some(Ru), true))
        );
        assert_eq!((s.e.key_delay_us(APP), s.e.key_delay_us("x")), (3000, 7));
        // Strict (built in for code editors): no early switch, a wider margin.
        let mut s = Sim::new(|_| {}, Stub::default());
        let vscode = |s: &mut Sim, c| {
            let k = s.key(c, Ru);
            s.e.on_key(k, Ru, "com.microsoft.VSCode")
        };
        let acts: Vec<Action> = "ште ".chars().map(|c| vscode(&mut s, c)).collect();
        assert_eq!(acts, none(4));
        s.layout = Ru;
        assert_eq!(
            s.typ("ште ", Ru).last(),
            Some(&rep(3, "int", Some(En), true))
        );
    }

    #[test]
    fn disabled_does_nothing_and_drops_state() {
        let mut s = Sim::plain();
        s.typ("ghb", En);
        s.e.set_settings(Settings {
            enabled: false,
            ..Settings::default()
        });
        assert_eq!(s.typ("x ", En), none(2));
        assert_eq!(s.convert(), Action::None);
        s.e.set_settings(Settings {
            early_switch: false,
            ..Settings::default()
        });
        // `ghbx dtn` is on screen: only `dtn` is the current word.
        assert_eq!(s.typ("dtn", En), none(3));
        assert_eq!(s.convert(), rep(3, "вет", Some(Ru), false));
    }

    #[test]
    fn changing_exclusions_resets_other_changes_keep() {
        let excl = |sound| Settings {
            early_switch: false,
            excluded_apps: vec!["com.other".into()],
            sound,
            ..Settings::default()
        };
        let mut s = Sim::plain();
        s.typ("hello", En);
        s.e.set_settings(excl(false));
        assert_eq!(s.convert(), Action::None);
        s.typ("hello", En);
        s.e.set_settings(excl(true));
        assert_eq!(s.convert(), rep(5, "руддщ", Some(Ru), false));
    }

    #[test]
    fn learning_gets_only_letter_words() {
        let mut s = Sim::plain();
        s.typ("123 ntcn1 hello ", En);
        s.e.on_reset();
        assert_eq!(s.calls(), [format!("accepted:hello:En:{APP}")]);
        let mut s = Sim::plain();
        s.typ("ntcn1", En);
        assert_eq!(s.convert(), rep(5, "тест1", Some(Ru), false));
        assert!(s.calls().is_empty());
    }

    #[test]
    fn backspace_on_empty_buffer_drops_previous_word() {
        let mut s = Sim::plain();
        s.typ("hello ", En);
        s.press(KeyInput {
            keycode: 51,
            ..KeyInput::default()
        });
        assert_eq!(s.convert(), Action::None);
    }

    #[test]
    fn no_undo_across_return_or_tab() {
        for b in ["\n", "\t"] {
            let mut s = Sim::plain();
            assert_eq!(
                s.typ(&format!("ghbdtn{b}"), En),
                with_last(none(7), rep(6, "привет", Some(Ru), true))
            );
            assert_eq!(s.convert(), Action::None);
            assert!(s.calls().is_empty());
            // A word kept before the break is not converted either; it is still accepted.
            let mut s = Sim::plain();
            s.typ(&format!("hello {b}"), En);
            assert_eq!(s.convert(), Action::None);
            s.e.on_reset();
            assert_eq!(s.calls(), [format!("accepted:hello:En:{APP}")]);
        }
    }

    #[test]
    fn trailing_period_in_english_word() {
        let mut s = Sim::plain();
        // EN `.` is RU `ю`, so it stays in the word; the detector strips it.
        assert_eq!(s.typ("hello. ", En), none(7));
        // RU `.` is shift+7 (EN `&`): a boundary, re-posted after the switch.
        let mut want = none(8);
        want[6] = rep(6, "привет", Some(Ru), true);
        assert_eq!(s.typ("ghbdtn& ", En), want);
    }

    #[test]
    fn no_switch_inside_a_token_until_whitespace() {
        let mut s = Sim::plain();
        // `/` and `_` type themselves in both layouts: they glue a token.
        assert_eq!(s.typ("ghbdtn/ghbdtn_ghbdtn ", En), none(21));
        assert_eq!(
            s.typ("ghbdtn ", En),
            with_last(none(7), rep(6, "привет", Some(Ru), true))
        );
        // No early switch inside a token either.
        let mut s = Sim::new(|_| {}, Stub::default());
        assert_eq!(s.typ("a/ghbdtn ", En), none(9));
        // A Latin token typed in the Russian layout is still fixed.
        let mut s = Sim::plain();
        s.layout = Ru;
        assert_eq!(
            s.typ("hello/", En),
            with_last(none(6), rep(5, "hello", Some(En), true))
        );
        // Backspace over the glue key ends the token; over a word key it does not.
        let bs = KeyInput {
            keycode: 51,
            ..KeyInput::default()
        };
        let mut s = Sim::plain();
        s.typ("a/", En);
        s.press(bs);
        s.press(bs);
        assert_eq!(
            s.typ("ghbdtn ", En).pop().unwrap(),
            rep(6, "привет", Some(Ru), true)
        );
        let mut s = Sim::plain();
        s.typ("a/b", En);
        s.press(bs);
        assert_eq!(s.typ("ghbdtn ", En), none(7));
        // No two-capitals fix with a digit or inside a token.
        let mut s = Sim::plain();
        assert_eq!(s.typ("OAuth2 a/HEllo ", En), none(15));
    }

    #[test]
    fn previous_word_language_is_a_prior() {
        // `луфы` is `keas` typed in the Russian layout: kept on its own.
        let after = |first: &str, reset: bool| {
            let mut s = Sim::plain();
            s.typ(first, En);
            if reset {
                s.e.on_reset();
            }
            s.layout = Ru;
            s.typ("keas ", En).pop().unwrap()
        };
        let switch = rep(4, "keas", Some(En), true);
        assert_eq!(after("hello ", false), switch);
        // Return keeps the context, a reset drops it, a short word does not set it.
        assert_eq!(after("hello\n", false), switch);
        assert_eq!(after("hello ", true), Action::None);
        assert_eq!(after("hi ", false), Action::None);
        // A word converted by hand sets it by the same rule (`fcby` is `асин` typed in EN).
        let converted = |first: &str| {
            let mut s = Sim::plain();
            s.typ(first, En);
            s.convert();
            s.layout = En;
            s.typ("fcby ", En).pop().unwrap()
        };
        assert_eq!(converted("hello "), rep(4, "асин", Some(Ru), true));
        assert_eq!(converted("hi "), Action::None);
    }

    #[test]
    fn short_word_before_a_switched_one_is_fixed_too() {
        let mut s = Sim::plain();
        assert_eq!(
            s.typ("z ghbdtn ", En),
            with_last(none(9), rep(8, "я привет", Some(Ru), true))
        );
        // Only the switched word is reported, never the short one as typed.
        s.typ("vbh ", En);
        assert_eq!(s.calls(), [format!("accepted:привет:Ru:{APP}")]);
        // Not retro-fixed: a reading that is no top word, two spaces, an exception.
        let fixed = |s: &mut Sim, text: &str| s.typ(text, En).pop().unwrap();
        let only = rep(6, "привет", Some(Ru), true);
        assert_eq!(fixed(&mut Sim::plain(), "I ghbdtn "), only);
        assert_eq!(fixed(&mut Sim::plain(), "z  ghbdtn "), only);
        let stub = Stub {
            exc: vec!["z"],
            ..Stub::default()
        };
        let mut s = Sim::new(|s| s.early_switch = false, stub);
        assert_eq!(fixed(&mut s, "z ghbdtn "), only);
    }

    #[test]
    fn undo_after_a_retro_fix_restores_both_words() {
        let mut s = Sim::plain();
        s.typ("z ghbdtn ", En);
        assert_eq!(s.convert(), rep(9, "z ghbdtn ", Some(En), false));
        assert_eq!(s.calls(), ["undo:ghbdtn:En"]);
        // Early switch: the short word joins it, and undo restores both.
        let mut s = Sim::new(|_| {}, Stub::default());
        assert_eq!(
            s.typ("z ghbd", En),
            with_last(none(6), rep(5, "я при", Some(Ru), true))
        );
        assert_eq!(s.convert(), rep(6, "z ghbd", Some(En), false));
        assert_eq!(s.calls(), ["undo:ghbd:En"]);
        assert_eq!(s.typ("tn ", En), none(3));
    }

    #[test]
    fn three_layouts_same_reading_picks_the_layout_then_convert_cycles() {
        let km = KeyMap::en_ru_xx();
        let settings = |auto_switch| Settings {
            early_switch: false,
            auto_switch,
            ..Settings::default()
        };
        let det = Detector::embedded(&[En, Ru, Xx]);
        let mut e = Engine::new(
            KeyMap::en_ru_xx(),
            det,
            settings(true),
            Box::new(Stub::default()),
        );
        let key = |l, c| {
            let (keycode, shift) = if c == ' ' {
                (49, false)
            } else {
                km.key_for(l, c).unwrap()
            };
            KeyInput {
                keycode,
                shift,
                ..KeyInput::default()
            }
        };
        let typ = |e: &mut Engine| {
            let mut last = Action::None;
            for c in "ghbdtn ".chars() {
                last = e.on_key(key(En, c), En, APP);
            }
            last
        };
        // RU and its copy read `привет` alike: the Auto partner of EN, then the one typed in last.
        assert_eq!(typ(&mut e), rep(6, "привет", Some(Ru), true));
        e.on_reset();
        e.on_key(key(Xx, 'д'), Xx, APP);
        e.on_reset();
        // XX, typed in last, wins; EN-XX is hotkey only.
        assert_eq!(typ(&mut e), Action::None);
        e.on_reset();
        e.set_settings(settings(false));
        assert_eq!(typ(&mut e), Action::None);
        assert_eq!(e.on_convert_last(En), rep(7, "привет ", Some(Ru), false));
        assert_eq!(e.on_convert_last(Ru), rep(7, "привет ", Some(Xx), false));
        assert_eq!(e.on_convert_last(Xx), rep(7, "ghbdtn ", Some(En), false));
    }

    #[test]
    fn convert_last_skips_a_reading_identical_to_the_screen() {
        let km = KeyMap::en_ru_xx();
        let det = Detector::embedded(&[En, Ru, Xx]);
        let mut e = Engine::new(
            KeyMap::en_ru_xx(),
            det,
            Settings::default(),
            Box::new(Stub::default()),
        );
        for c in "привет ".chars() {
            let (keycode, shift) = if c == ' ' {
                (49, false)
            } else {
                km.key_for(Ru, c).unwrap()
            };
            let k = KeyInput {
                keycode,
                shift,
                ..KeyInput::default()
            };
            assert_eq!(e.on_key(k, Ru, APP), Action::None);
        }
        // Xx reads the same keys as `привет` too (a dictionary word); converting to it would
        // change nothing on screen, so EN wins.
        assert_eq!(e.on_convert_last(Ru), rep(7, "ghbdtn ", Some(En), false));
    }
}
