//! `Session`: the platform-neutral part of a running service. It owns the settings, the
//! engine, the user data and the store; the platform layer (crates/mac, the Windows port)
//! adds the keyboard hook, layout switching, injection and its threads around it.
//!
//! Lock order: store, settings, engine, user (`save` holds the store while it reads the rest). Locks ignore poison: a panic caught
//! in a keyboard callback must not turn every later keystroke into another panic.

use crate::detect::{Detector, Evidence};
use crate::engine::{Engine, LearnSink, Stat};
use crate::io;
use crate::layout::{KeyMap, Lang};
use crate::learn::{LEARNED_CAP, LearnReport, UserData, parse_import, text_words};
use crate::settings::Settings;
use crate::store::{Data, Store, write_atomic};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// "Learn from my text" limits: a text file, not a dump.
const LEARN_TEXT_MAX: u64 = 8 << 20;
const LEARN_LINE_MAX: usize = 65_536;

/// Locks ignoring poison (see the module doc).
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Rejected input, or a failed read or write; the message is for the user.
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Invalid(String),
    Io(String),
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Error {
        Error::Io(e.to_string())
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Invalid(m) | Error::Io(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for Error {}

/// The engine's view of the shared user data, locked per call.
struct SharedUser(Arc<Mutex<UserData>>);

impl SharedUser {
    fn get(&self) -> MutexGuard<'_, UserData> {
        lock(&self.0)
    }
}

impl Evidence for SharedUser {
    fn is_exception(&self, w: &str) -> bool {
        self.get().is_exception(w)
    }
    fn learned(&self, w: &str, lang: Lang) -> u32 {
        self.get().learned(w, lang)
    }
    fn app_prior(&self, app: &str, lang: Lang) -> f32 {
        self.get().app_prior(app, lang)
    }
    fn is_exception_prefix(&self, p: &str) -> bool {
        self.get().is_exception_prefix(p)
    }
    fn margin_adj(&self, from: Lang, to: Lang) -> f32 {
        self.get().margin_adj(from, to)
    }
}

impl LearnSink for SharedUser {
    fn undo(&mut self, w: &str, lang: Lang) {
        self.get().undo(w, lang)
    }
    fn manual(&mut self, w: &str, lang: Lang) {
        self.get().manual(w, lang)
    }
    fn accepted(&mut self, w: &str, lang: Lang, app: &str) {
        self.get().accepted(w, lang, app)
    }
    fn autoreplace(&self, w: &str) -> Option<String> {
        self.get().autoreplace(w)
    }
    fn count(&mut self, from: Lang, to: Lang, s: Stat) {
        self.get().count(from, to, s)
    }
}

pub struct Session {
    settings: Mutex<Settings>,
    engine: Mutex<Engine>,
    /// Shared with the engine. Lock it only briefly: the keyboard callback waits on it.
    user: Arc<Mutex<UserData>>,
    store: Mutex<Store>,
    save_failed: AtomicBool,
    /// For the platform layer (repost chars, convert selection); the engine owns its own copies.
    keymap: KeyMap,
    detector: Detector,
}

impl Session {
    /// Loads user data from `store_dir` and builds the engine for the layouts in `keymap`.
    /// Returns the load notes (skipped rows, quarantined files) for the UI. Fails with
    /// `InvalidInput` when `keymap` has fewer than two layouts.
    pub fn load(store_dir: PathBuf, keymap: KeyMap) -> std::io::Result<(Session, Vec<String>)> {
        Self::load_with(store_dir, |_| Ok(keymap))
    }

    /// `load` with the key map built from the loaded settings (active languages, layouts).
    pub fn load_with(
        store_dir: PathBuf,
        keymap: impl FnOnce(&Settings) -> std::io::Result<KeyMap>,
    ) -> std::io::Result<(Session, Vec<String>)> {
        let store = Store::new(store_dir);
        let data = store.load()?;
        let keymap = keymap(&data.settings)?;
        if keymap.langs().len() < 2 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "fewer than two supported keyboard layouts are enabled",
            ));
        }
        let user = Arc::new(Mutex::new(UserData::from_data(&data, keymap.langs())));
        let engine = Engine::new(
            keymap.clone(),
            Detector::embedded(keymap.langs()),
            data.settings.clone(),
            Box::new(SharedUser(user.clone())),
        );
        let s = Session {
            settings: Mutex::new(data.settings),
            engine: Mutex::new(engine),
            user,
            store: Mutex::new(store),
            save_failed: AtomicBool::new(false),
            detector: Detector::embedded(keymap.langs()),
            keymap,
        };
        Ok((s, data.warnings))
    }

    /// Lock it only briefly: the keyboard callback waits on it.
    pub fn engine(&self) -> MutexGuard<'_, Engine> {
        lock(&self.engine)
    }

    pub fn keymap(&self) -> &KeyMap {
        &self.keymap
    }

    pub fn detector(&self) -> &Detector {
        &self.detector
    }

    pub fn settings(&self) -> Settings {
        lock(&self.settings).clone()
    }

    /// Applies `f` to the settings and hands them to the engine and the user data. Does not
    /// save. Returns true when `enabled` changed; settings that fail `Settings::validate` are
    /// refused (`Invalid`) and nothing changes.
    pub fn update(&self, f: impl FnOnce(&mut Settings)) -> Result<bool, Error> {
        let mut s = lock(&self.settings);
        let mut new = s.clone();
        f(&mut new);
        new.validate().map_err(Error::Invalid)?;
        let was = std::mem::replace(&mut *s, new).enabled;
        lock(&self.engine).set_settings(s.clone());
        lock(&self.user).set_learning(s.learning);
        Ok(was != s.enabled)
    }

    /// Writes everything if `force` or the user data changed (or the last write failed).
    pub fn save(&self, force: bool) -> std::io::Result<()> {
        let store = lock(&self.store);
        let mut d = Data {
            settings: self.settings(),
            exceptions: Vec::new(),
            autoreplace: Vec::new(),
            learned: Vec::new(),
            app_prior: Vec::new(),
            stats: Vec::new(),
            warnings: Vec::new(),
        };
        {
            let mut u = lock(&self.user);
            let dirty = u.take_dirty() | self.save_failed.swap(false, Relaxed);
            if !dirty && !force {
                return Ok(());
            }
            u.write_into(&mut d);
        }
        let r = store.save(&d);
        if r.is_err() {
            self.save_failed.store(true, Relaxed);
        }
        r
    }

    /// Applies `f` to the live user data and saves right away.
    fn edit(&self, f: impl FnOnce(&mut UserData) -> Result<(), String>) -> Result<(), Error> {
        f(&mut lock(&self.user)).map_err(Error::Invalid)?;
        Ok(self.save(true)?)
    }

    /// Sorted.
    pub fn exceptions(&self) -> Vec<String> {
        lock(&self.user).exceptions()
    }

    pub fn add_exception(&self, word: &str) -> Result<(), Error> {
        self.edit(|u| u.add_exception(word))
    }

    pub fn remove_exception(&self, word: &str) -> Result<(), Error> {
        self.edit(|u| {
            u.remove_exception(word);
            Ok(())
        })
    }

    /// Sorted by `from`.
    pub fn autoreplace(&self) -> Vec<(String, String)> {
        lock(&self.user).autoreplace_pairs()
    }

    pub fn set_autoreplace(&self, from: &str, to: &str) -> Result<(), Error> {
        self.edit(|u| u.set_autoreplace(from, to))
    }

    pub fn remove_autoreplace(&self, from: &str) -> Result<(), Error> {
        self.edit(|u| {
            u.remove_autoreplace(from);
            Ok(())
        })
    }

    /// Sorted by (word, lang).
    pub fn learned(&self) -> Vec<(String, Lang, u32)> {
        lock(&self.user).learned_rows()
    }

    pub fn forget_learned(&self, word: &str, lang: Lang) -> Result<(), Error> {
        self.edit(|u| {
            u.forget_learned(word, lang);
            Ok(())
        })
    }

    /// Also resets the adaptive thresholds (`stats.csv`).
    pub fn clear_learned(&self) -> Result<(), Error> {
        self.edit(|u| {
            u.clear_learned();
            Ok(())
        })
    }

    /// Imports a UTF-8 TXT (exceptions) or CSV (autoreplace, learned) file and saves. Reading
    /// and parsing happen before taking the user lock (the keyboard callback waits on it).
    /// `Replace` with no valid rows is refused (`Invalid`) and changes nothing. Learned rows
    /// pass the same privacy filter as loaded ones; a row rejected after parsing is reported
    /// with line 0.
    pub fn import_file(
        &self,
        kind: io::Kind,
        path: &Path,
        mode: io::Mode,
    ) -> Result<io::Report, Error> {
        let p = path.display();
        let text = std::fs::read_to_string(path).map_err(|e| Error::Io(format!("{p}: {e}")))?;
        let (parsed, mut r) = parse_import(kind, &text);
        lock(&self.user)
            .apply(parsed, mode, &mut r)
            .map_err(|e| Error::Invalid(format!("{p}: {e}")))?;
        self.save(true)?;
        Ok(r)
    }

    /// "Learn from my text" (Task 30): learns the words of a UTF-8 text file that are missing
    /// from the dictionary and occur at least twice, then saves. Only those words are kept,
    /// never the text. Refused (`Invalid`) with learning off and for a file that is not plain
    /// text: over LEARN_TEXT_MAX bytes, not UTF-8, with a NUL or a line over LEARN_LINE_MAX
    /// chars. Counting happens before taking the user lock.
    pub fn learn_text_file(&self, path: &Path) -> Result<LearnReport, Error> {
        let p = path.display();
        let bad = |m: &str| Err(Error::Invalid(format!("{p}: {m}")));
        if !self.settings().learning {
            return bad("обучение выключено");
        }
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .and_then(|f| f.take(LEARN_TEXT_MAX + 1).read_to_end(&mut bytes))
            .map_err(|e| Error::Io(format!("{p}: {e}")))?;
        if bytes.len() as u64 > LEARN_TEXT_MAX {
            return bad(&format!("файл больше {} МБ", LEARN_TEXT_MAX >> 20));
        }
        let Ok(text) = String::from_utf8(bytes) else {
            return bad("это не текст в UTF-8");
        };
        if text.contains('\0') {
            return bad("это не текстовый файл");
        }
        if let Some(n) = text
            .lines()
            .position(|l| l.chars().count() > LEARN_LINE_MAX)
        {
            return bad(&format!(
                "строка {} длиннее {LEARN_LINE_MAX} символов",
                n + 1
            ));
        }
        let (mut words, mut r) = text_words(&text, &self.keymap, &self.detector);
        // Words past the cap would only be skipped, under the lock the keyboard callback waits on.
        r.skipped += words.len().saturating_sub(LEARNED_CAP);
        words.truncate(LEARNED_CAP);
        lock(&self.user).learn_words(words, &mut r);
        self.save(true)?;
        Ok(r)
    }

    /// Writes the canonical form of one list atomically (temp file next to `path`, then rename).
    pub fn export_file(&self, kind: io::Kind, path: &Path) -> Result<(), Error> {
        let p = path.display();
        let (Some(dir), Some(name)) = (path.parent(), path.file_name().and_then(|n| n.to_str()))
        else {
            return Err(Error::Invalid(format!("{p}: not a file path")));
        };
        let text = lock(&self.user).export(kind);
        write_atomic(dir, name, &text).map_err(|e| Error::Io(format!("{p}: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::AtomicU32;

    fn tmp() -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Relaxed);
        std::env::temp_dir().join(format!("tabswitcher-session-{}-{n}", std::process::id()))
    }

    /// A session over an empty store (no seeded exceptions).
    fn session(dir: &Path) -> Session {
        fs::create_dir_all(dir).unwrap();
        fs::write(dir.join("exceptions.txt"), "").unwrap();
        Session::load(dir.to_path_buf(), KeyMap::us_russian())
            .unwrap()
            .0
    }

    #[test]
    fn import_export_roundtrip_through_files() {
        let (a, b) = (tmp(), tmp());
        let p = |n: &str| a.join(n);
        let inputs = [
            (io::Kind::Exceptions, "ssh\ngit\nbad word\n", 1),
            (
                io::Kind::Autoreplace,
                "from,to\nbtw,\"by the way, ok\"\n",
                0,
            ),
            (
                io::Kind::Learned,
                "word,lang,count\nkek,en,3\nпривет,ru,2\n",
                0,
            ),
        ];
        let u = session(&a);
        for (kind, text, errors) in inputs {
            fs::write(p("in"), text).unwrap();
            let r = u.import_file(kind, &p("in"), io::Mode::Merge).unwrap();
            assert_eq!(r.errors.len(), errors, "{kind:?}: {r:?}");
            u.export_file(kind, &p("out")).unwrap();
            let v = session(&b);
            let r = v.import_file(kind, &p("out"), io::Mode::Replace).unwrap();
            assert!(r.errors.is_empty(), "{kind:?}: {r:?}");
            v.export_file(kind, &p("again")).unwrap();
            let out = fs::read_to_string(p("out")).unwrap();
            assert_eq!(fs::read_to_string(p("again")).unwrap(), out);
            assert!(!out.is_empty() && r.added > 0, "{kind:?}");
        }
        assert_eq!(u.exceptions(), vec!["git".to_string(), "ssh".into()]);

        // Replace with an empty or wrong-kind file is refused and wipes nothing.
        for text in ["", "from,to\nbtw,by the way\nomg,wow\n"] {
            fs::write(p("in"), text).unwrap();
            let e = u.import_file(io::Kind::Exceptions, &p("in"), io::Mode::Replace);
            assert!(matches!(e, Err(Error::Invalid(_))), "{e:?}");
        }
        assert_eq!(u.exceptions(), vec!["git".to_string(), "ssh".into()]);

        fs::write(p("bin"), [0xff, 0xfe, 0x00]).unwrap();
        let e = u
            .import_file(io::Kind::Exceptions, &p("bin"), io::Mode::Merge)
            .unwrap_err();
        assert!(matches!(e, Error::Io(_)), "{e:?}");
        let names: Vec<_> = fs::read_dir(&a)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().all(|n| !n.contains(".tmp-")), "{names:?}");
        // Imports were saved to the store.
        let (again, _) = Session::load(a.clone(), KeyMap::us_russian()).unwrap();
        assert_eq!(again.exceptions(), u.exceptions());
        assert_eq!(again.learned(), u.learned());
        for d in [a, b] {
            fs::remove_dir_all(d).unwrap();
        }
    }

    #[test]
    fn crud_saves_and_update_reports_pause() {
        let dir = tmp();
        let s = session(&dir);
        s.add_exception("Git").unwrap();
        assert!(matches!(
            s.add_exception("two words"),
            Err(Error::Invalid(_))
        ));
        s.set_autoreplace("btw", "by the way").unwrap();
        assert_eq!(s.update(|x| x.enabled = false), Ok(true));
        assert_eq!(s.update(|x| x.sound = true), Ok(false));
        let five = vec![Lang::En, Lang::Ru, Lang::En, Lang::Ru, Lang::En];
        let e = s.update(|x| (x.languages, x.sound) = (five, false));
        assert!(matches!(e, Err(Error::Invalid(_))), "{e:?}");
        assert!(s.settings().sound && s.settings().languages.is_empty());
        let (t, _) = Session::load(dir.clone(), KeyMap::us_russian()).unwrap();
        assert_eq!(t.exceptions(), vec!["git".to_string()]);
        assert_eq!(t.autoreplace(), vec![("btw".into(), "by the way".into())]);
        // update() does not save; the add/set calls above did, before it.
        assert!(t.settings().enabled);
        s.save(false).unwrap();
        let (t, _) = Session::load(dir.clone(), KeyMap::us_russian()).unwrap();
        assert!(t.settings().enabled, "nothing dirty, nothing forced");
        s.save(true).unwrap();
        let (t, _) = Session::load(dir.clone(), KeyMap::us_russian()).unwrap();
        assert!(!t.settings().enabled && t.settings().sound);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn learn_text_file_keeps_words_not_text() {
        let dir = tmp();
        let s = session(&dir);
        let f = dir.join("in.txt");
        fs::write(&f, "Деплой в kubernetes, потом деплой.\nkubernetes упал\n").unwrap();
        let r = s.learn_text_file(&f).unwrap();
        assert_eq!((r.words_seen, r.added), (7, 2), "{r:?}");
        let (again, _) = Session::load(dir.clone(), KeyMap::us_russian()).unwrap();
        assert_eq!(again.learned(), s.learned());
        assert_eq!(s.learned().len(), 2);
        // Only the words reached the store.
        for e in fs::read_dir(&dir).unwrap() {
            let p = e.unwrap().path();
            if p != f {
                let t = fs::read_to_string(&p).unwrap_or_default();
                assert!(!t.contains("потом") && !t.contains("упал"), "{p:?}");
            }
        }
        let long = format!("{}\n", "a".repeat(LEARN_LINE_MAX + 1));
        for bad in [&[0xffu8, 0xfe][..], b"text\0text", long.as_bytes()] {
            fs::write(&f, bad).unwrap();
            let e = s.learn_text_file(&f);
            assert!(matches!(e, Err(Error::Invalid(_))), "{e:?}");
        }
        fs::write(&f, "zxq zxq").unwrap();
        s.update(|x| x.learning = false).unwrap();
        assert!(matches!(s.learn_text_file(&f), Err(Error::Invalid(_))));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn load_refuses_a_single_layout() {
        let km = KeyMap::new(&[(Lang::En, &[(0, 'a', 'A')])]);
        let e = Session::load(tmp(), km).err().unwrap();
        assert_eq!(e.kind(), std::io::ErrorKind::InvalidInput);
    }
}

/// Callback-logic latency without the OS:
/// `cargo test --release -p tabswitcher-core bench -- --ignored --nocapture`.
#[cfg(test)]
mod bench {
    use super::*;
    use crate::engine::{Action, KeyInput};
    use crate::inject;
    use std::time::Instant;

    const RU: &str = "привет как дела сегодня хорошая погода давайте встретимся завтра в офисе обсудим проект \
        отправь мне файл пожалуйста спасибо большое увидимся позже что нового сделаем быстро";
    const EN: &str = "hello how are you today the weather is nice let us meet tomorrow at the office \
        and discuss the project please send me the file thank you very much see you later";

    #[test]
    #[ignore]
    fn callback_latency() {
        let dir = std::env::temp_dir().join(format!("tabs-bench-{}", std::process::id()));
        let (s, _) = Session::load(dir.clone(), KeyMap::us_russian()).unwrap();
        let km = s.keymap();
        let mut ns: Vec<u64> = Vec::new();
        let (mut layout, mut replaces) = (Lang::En, 0);
        // Rounds 0-5 warm up untimed: the embedded models are paged in on first use (one-time
        // page faults, not callback logic). Rounds 6-11 are measured.
        for round in 0..12 {
            if round == 6 {
                (ns, replaces) = (Vec::new(), 0);
            }
            for (words, lang) in [(RU, Lang::Ru), (EN, Lang::En)] {
                for w in words.split(' ') {
                    // Rounds 0-2 (6-8): right layout; 3-5 (9-11): the other one (the engine must switch).
                    layout = match (round % 6 < 3, lang) {
                        (true, _) => lang,
                        (false, Lang::En) => Lang::Ru,
                        (false, _) => Lang::En,
                    };
                    for c in w.chars().chain([' ']) {
                        let (keycode, shift) = if c == ' ' {
                            (49, false)
                        } else {
                            km.key_for(lang, c).unwrap()
                        };
                        let k = KeyInput {
                            keycode,
                            shift,
                            ..KeyInput::default()
                        };
                        let t = Instant::now();
                        // Mirrors the mac tap's key_down: lock, on_key, and plan on a replacement.
                        let a = s.engine().on_key(k, layout, "bench");
                        if let Action::Replace {
                            delete,
                            insert,
                            switch_to,
                            repost,
                        } = &a
                        {
                            let l = switch_to.unwrap_or(layout);
                            let trig = repost.then_some((keycode, shift, false));
                            std::hint::black_box(inject::plan(*delete, insert, trig, l, km, 20));
                            replaces += 1;
                            layout = l;
                        }
                        ns.push(t.elapsed().as_nanos() as u64);
                    }
                }
            }
        }
        let _ = (layout, std::fs::remove_dir_all(dir));
        ns.sort_unstable();
        let p = |q: f64| ns[((ns.len() - 1) as f64 * q) as usize] as f64 / 1000.0;
        println!(
            "keys={} replacements={} p50={:.1}us p99={:.1}us max={:.1}us",
            ns.len(),
            replaces,
            p(0.5),
            p(0.99),
            *ns.last().unwrap() as f64 / 1000.0
        );
        assert!(p(0.99) < 1000.0, "p99 over 1 ms");
    }
}
