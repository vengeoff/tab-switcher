//! `Service`: loads the store, builds the engine, runs the event tap, saves user data.

use crate::hotkey::Hotkeys;
use crate::input_source::{Sources, main_async};
use crate::tap;
use core_foundation::runloop::CFRunLoop;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, RwLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tabswitcher_core::detect::{Detector, Evidence};
use tabswitcher_core::engine::{Engine, LearnSink};
use tabswitcher_core::layout::{KeyMap, Lang};
use tabswitcher_core::learn::UserData;
use tabswitcher_core::settings::Settings;
use tabswitcher_core::store::{Data, Store};

const SAVE_EVERY: Duration = Duration::from_secs(30);
/// `layout` / `switch_target` value for none; any other value is `Lang as u8`.
const NO_LAYOUT: u8 = u8::MAX;

unsafe extern "C" {
    fn pthread_main_np() -> i32;
}

/// True on the process's main thread.
pub(crate) fn on_main_thread() -> bool {
    // SAFETY: plain libc query, no arguments.
    unsafe { pthread_main_np() != 0 }
}

/// Locks ignoring poison: a panic caught in the tap callback must not turn every later
/// keystroke into another panic.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A switch (automatic or convert-last) replaced `from` with `to`, now typed in `lang`.
    Switched {
        from: String,
        to: String,
        lang: Lang,
    },
    /// The current input source became one of the active layouts.
    Layout(Lang),
    Paused(bool),
}

#[derive(Debug)]
pub enum ServiceError {
    /// A required keyboard layout is missing or unreadable.
    Layout(String),
    Store(std::io::Error),
    /// The event tap could not be created: Accessibility / Input Monitoring not granted.
    Tap,
    /// `Service::start` was called off the main thread.
    NotMainThread,
}

impl std::fmt::Display for ServiceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ServiceError::Layout(m) => f.write_str(m),
            ServiceError::Store(e) => write!(f, "cannot load user data: {e}"),
            ServiceError::Tap => f.write_str(
                "cannot create the event tap: allow Tab Switcher in System Settings > \
                 Privacy & Security > Accessibility and Input Monitoring",
            ),
            ServiceError::NotMainThread => f.write_str(
                "Service::start must be called on the main thread \
                 (keyboard layout APIs are main-thread only)",
            ),
        }
    }
}

impl std::error::Error for ServiceError {}

/// Called on the tap thread or the main thread; must return quickly. See `Service::set_listener`.
pub type Listener = Box<dyn Fn(Event) + Send + Sync>;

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
}

/// State shared by the service, the tap thread, the saver and selection workers.
/// Lock order: settings, engine, user (hotkeys and store are leaves).
pub(crate) struct Inner {
    settings: Mutex<Settings>,
    pub engine: Mutex<Engine>,
    user: Arc<Mutex<UserData>>,
    pub hotkeys: Mutex<Hotkeys>,
    pub delay_us: AtomicU32,
    /// For the tap (repost chars) and convert-selection; the engine owns its own copy.
    pub keymap: KeyMap,
    pub detector: Detector,
    sources: Sources,
    layout: AtomicU8,
    /// Layout `switch_layout` asked the system for, until the system reports it (NO_LAYOUT: none).
    switch_target: AtomicU8,
    listener: RwLock<Option<Listener>>,
    store: Mutex<Store>,
    save_failed: AtomicBool,
    pub selecting: AtomicBool,
}

impl Inner {
    /// Cached current layout; None when the input source is none of the active layouts.
    pub fn layout(&self) -> Option<Lang> {
        decode(self.layout.load(Relaxed))
    }

    /// A switch is under way: the system may still type in the old layout.
    pub fn switch_pending(&self) -> bool {
        self.switch_target.load(Relaxed) != NO_LAYOUT
    }

    /// Reset paths: forget a switch that never reached the system.
    pub fn clear_switch(&self) {
        self.switch_target.store(NO_LAYOUT, Relaxed);
    }

    fn set_layout(&self, l: Option<Lang>) {
        let code = l.map_or(NO_LAYOUT, |l| l as u8);
        if self.layout.swap(code, Relaxed) != code
            && let Some(l) = l
        {
            self.emit(Event::Layout(l));
        }
    }

    /// Main thread only (TIS).
    pub fn refresh_layout(&self) {
        let cur = self.sources.current();
        let code = self.switch_target.load(Relaxed);
        if !settled(decode(code), cur) {
            // A refresh queued before the switch ran: keep the cache on the target.
            return;
        }
        // Only the target seen above: a newer switch from the tap thread stays pending.
        let _ = self
            .switch_target
            .compare_exchange(code, NO_LAYOUT, Relaxed, Relaxed);
        self.set_layout(cur);
    }

    /// `refresh_layout` on the main queue, for the tap thread.
    pub fn refresh_layout_async(self: &Arc<Self>) {
        extern "C" fn run(ctx: *mut c_void) {
            // SAFETY: ctx is the Arc leaked below, reclaimed exactly once.
            let inner = unsafe { Arc::from_raw(ctx as *const Inner) };
            inner.refresh_layout();
        }
        main_async(Arc::into_raw(self.clone()) as *mut c_void, run);
    }

    /// Updates the cache now (engine contract) and switches the system layout on the main queue,
    /// then refreshes there, so the target clears without waiting for a change notification.
    pub fn switch_layout(self: &Arc<Self>, l: Lang) {
        extern "C" fn run(ctx: *mut c_void) {
            // SAFETY: ctx is the Box leaked below, reclaimed exactly once.
            let (inner, l) = *unsafe { Box::from_raw(ctx as *mut (Arc<Inner>, Lang)) };
            if let Some(s) = inner.sources.get(l) {
                s.select();
            }
            inner.refresh_layout();
        }
        self.switch_target.store(l as u8, Relaxed);
        self.set_layout(Some(l));
        main_async(
            Box::into_raw(Box::new((self.clone(), l))) as *mut c_void,
            run,
        );
    }

    pub fn emit(&self, e: Event) {
        if let Some(f) = &*self.listener.read().unwrap_or_else(PoisonError::into_inner) {
            f(e);
        }
    }

    fn update(&self, f: impl FnOnce(&mut Settings)) {
        let mut s = lock(&self.settings);
        let was = s.enabled;
        f(&mut s);
        *lock(&self.hotkeys) = Hotkeys::from_settings(&s);
        self.delay_us.store(s.key_delay_us, Relaxed);
        lock(&self.engine).set_settings(s.clone());
        lock(&self.user).set_learning(s.learning);
        let now = s.enabled;
        drop(s);
        if was != now {
            self.emit(Event::Paused(!now));
        }
    }

    /// Pause hotkey: flips `enabled` and persists it off the tap thread.
    pub fn toggle_pause(self: &Arc<Self>) {
        self.update(|s| s.enabled = !s.enabled);
        let inner = self.clone();
        thread::spawn(move || inner.save(true));
    }

    /// Writes everything if `force` or the user data changed (or the last write failed).
    fn save(&self, force: bool) -> std::io::Result<()> {
        let store = lock(&self.store);
        let mut d = Data {
            settings: lock(&self.settings).clone(),
            exceptions: Vec::new(),
            autoreplace: Vec::new(),
            learned: Vec::new(),
            app_prior: Vec::new(),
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
}

fn decode(code: u8) -> Option<Lang> {
    Lang::ALL.get(code as usize).copied()
}

/// True when no switch is pending or the system reached its `target`: `refresh_layout` may
/// then clear the target and take the system layout `cur` into the cache.
fn settled(target: Option<Lang>, cur: Option<Lang>) -> bool {
    target.is_none() || cur == target
}

struct Threads {
    run_loop: CFRunLoop,
    tap: JoinHandle<()>,
    stop_saver: mpsc::Sender<()>,
    saver: JoinHandle<()>,
}

pub struct Service {
    inner: Arc<Inner>,
    threads: Mutex<Option<Threads>>,
    warnings: Vec<String>,
}

impl Service {
    /// Loads user data from `store_dir`, builds the key map from the enabled layouts and
    /// starts the event tap on its own thread. Call it on the main thread (it uses TIS, which
    /// must stay on one thread), and keep the main run loop running: layout switches and
    /// layout-change notifications are handled there. Off the main thread it returns
    /// `ServiceError::NotMainThread`.
    pub fn start(store_dir: PathBuf) -> Result<Service, ServiceError> {
        if !on_main_thread() {
            return Err(ServiceError::NotMainThread);
        }
        let sources = Sources::find().map_err(ServiceError::Layout)?;
        let (km_engine, keymap) = (
            sources.keymap().map_err(ServiceError::Layout)?,
            sources.keymap().map_err(ServiceError::Layout)?,
        );
        let store = Store::new(store_dir);
        let data = store.load().map_err(ServiceError::Store)?;
        let user = Arc::new(Mutex::new(UserData::from_data(&data)));
        let s = data.settings;
        let engine = Engine::new(
            km_engine,
            Detector::embedded(keymap.langs()),
            s.clone(),
            Box::new(SharedUser(user.clone())),
        );
        let inner = Arc::new(Inner {
            hotkeys: Mutex::new(Hotkeys::from_settings(&s)),
            delay_us: AtomicU32::new(s.key_delay_us),
            settings: Mutex::new(s),
            engine: Mutex::new(engine),
            user,
            detector: Detector::embedded(keymap.langs()),
            keymap,
            sources,
            layout: AtomicU8::new(NO_LAYOUT),
            switch_target: AtomicU8::new(NO_LAYOUT),
            listener: RwLock::new(None),
            store: Mutex::new(store),
            save_failed: AtomicBool::new(false),
            selecting: AtomicBool::new(false),
        });
        inner.refresh_layout();
        let (run_loop, tap) = tap::spawn(inner.clone())?;
        let (stop_saver, rx) = mpsc::channel::<()>();
        let i = inner.clone();
        let saver = thread::spawn(move || {
            while rx.recv_timeout(SAVE_EVERY) == Err(RecvTimeoutError::Timeout) {
                // A failed write is retried next time (save_failed).
                let _ = i.save(false);
            }
        });
        Ok(Service {
            inner,
            threads: Mutex::new(Some(Threads {
                run_loop,
                tap,
                stop_saver,
                saver,
            })),
            warnings: data.warnings,
        })
    }

    /// The current input source, if it is one of the active layouts.
    pub fn layout(&self) -> Option<Lang> {
        self.inner.layout()
    }

    /// Skipped-row and first-run notes from loading the store, for the UI.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// Stops the tap and the saver, then saves. Idempotent; also run on drop.
    /// Call it (and drop the service) on the main thread, like `start`. From another thread it
    /// is still safe: the layout-notification observer's reference to the shared state is
    /// released on the main queue, so it frees only once the main run loop runs again.
    pub fn stop(&self) -> std::io::Result<()> {
        if let Some(Threads {
            run_loop,
            tap,
            stop_saver,
            saver,
        }) = lock(&self.threads).take()
        {
            // Repeated: a stop sent before the loop starts running is lost.
            while !tap.is_finished() {
                run_loop.stop();
                thread::sleep(Duration::from_millis(5));
            }
            let _ = tap.join();
            drop(stop_saver);
            let _ = saver.join();
        }
        lock(&self.inner.engine).on_reset();
        self.inner.save(false)
    }

    pub fn settings(&self) -> Settings {
        lock(&self.inner.settings).clone()
    }

    /// Applies `s` to the engine and hotkeys and writes it to disk.
    pub fn set_settings(&self, s: Settings) -> std::io::Result<()> {
        self.inner.update(|cur| *cur = s);
        self.inner.save(true)
    }

    /// Shared with the engine. Lock it only briefly: the tap waits on it.
    pub fn user(&self) -> Arc<Mutex<UserData>> {
        self.inner.user.clone()
    }

    pub fn save_now(&self) -> std::io::Result<()> {
        self.inner.save(true)
    }

    /// Sets the event listener. It is invoked inside the event-tap callback on the tap thread
    /// (`Switched`, `Paused`, `Layout` after our own switch) or on the main thread (`Layout`
    /// from the system notification). It must return quickly, must not block on the main
    /// thread (no `DispatchQueue.main.sync`: the tap would stall all keyboard input) and must
    /// not call `set_listener` (deadlock on the listener lock).
    pub fn set_listener(&self, f: Listener) {
        *self
            .inner
            .listener
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Some(f);
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_switch_settles_only_on_its_target() {
        use Lang::*;
        assert!(settled(None, Some(En)));
        assert!(settled(None, None));
        assert!(settled(Some(Ru), Some(Ru)));
        // Stale refresh before the select ran, or a layout outside the active set.
        assert!(!settled(Some(Ru), Some(En)));
        assert!(!settled(Some(Ru), None));
        for l in [En, Ru] {
            assert_eq!(decode(l as u8), Some(l));
        }
        assert_eq!(decode(NO_LAYOUT), None);
    }

    #[test]
    fn start_refuses_off_main_thread() {
        let r = thread::spawn(|| Service::start(std::env::temp_dir()).err())
            .join()
            .unwrap();
        assert!(matches!(r, Some(ServiceError::NotMainThread)), "{r:?}");
    }
}

/// Callback-logic latency without the OS: `cargo test --release -p tabswitcher-mac bench -- --ignored --nocapture`.
#[cfg(test)]
mod bench {
    use super::*;
    use crate::inject;
    use std::time::Instant;
    use tabswitcher_core::engine::{Action, KeyInput};

    const RU: &str = "привет как дела сегодня хорошая погода давайте встретимся завтра в офисе обсудим проект \
        отправь мне файл пожалуйста спасибо большое увидимся позже что нового сделаем быстро";
    const EN: &str = "hello how are you today the weather is nice let us meet tomorrow at the office \
        and discuss the project please send me the file thank you very much see you later";

    #[test]
    #[ignore]
    fn callback_latency() {
        let dir = std::env::temp_dir().join(format!("tabs-bench-{}", std::process::id()));
        let data = Store::new(dir.clone()).load().unwrap();
        let user = Arc::new(Mutex::new(UserData::from_data(&data)));
        let km = KeyMap::us_russian();
        let engine = Mutex::new(Engine::new(
            KeyMap::us_russian(),
            Detector::embedded(Lang::ALL),
            data.settings.clone(),
            Box::new(SharedUser(user)),
        ));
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
                        // Mirrors tap::key_down: lock, on_key, and plan on a replacement.
                        let a = engine.lock().unwrap().on_key(k, layout, "bench");
                        if let Action::Replace {
                            delete,
                            insert,
                            switch_to,
                            repost,
                        } = &a
                        {
                            let l = switch_to.unwrap_or(layout);
                            let trig = repost.then_some((keycode, shift, false));
                            std::hint::black_box(inject::plan(*delete, insert, trig, l, &km));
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
