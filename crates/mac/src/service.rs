//! `Service`: loads the store, builds the engine, runs the event tap, saves user data.

use crate::hotkey::Hotkeys;
use crate::input_source::{Sources, main_async};
use crate::tap;
use core_foundation::runloop::CFRunLoop;
use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use tabswitcher_core::layout::Lang;
pub(crate) use tabswitcher_core::session::lock;
use tabswitcher_core::session::{self, Session};
use tabswitcher_core::settings::Settings;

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
    /// Low-confidence hint: the word just finished may belong in layout `Lang` (Task 29).
    Hint(Lang),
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

/// State shared by the service, the tap thread, the saver and selection workers.
/// Lock order: hotkeys, then the session (settings, engine, user).
pub(crate) struct Inner {
    pub session: Session,
    pub hotkeys: Mutex<Hotkeys>,
    sources: Sources,
    layout: AtomicU8,
    /// Layout `switch_layout` asked the system for, until the system reports it (NO_LAYOUT: none).
    switch_target: AtomicU8,
    listener: RwLock<Option<Listener>>,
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

    fn update(&self, f: impl FnOnce(&mut Settings)) -> Result<(), session::Error> {
        // Held across the update so concurrent updates leave the hotkeys of the last one.
        let mut hk = lock(&self.hotkeys);
        let changed = self.session.update(f)?;
        let s = self.session.settings();
        *hk = Hotkeys::from_settings(&s);
        drop(hk);
        if changed {
            self.emit(Event::Paused(!s.enabled));
        }
        Ok(())
    }

    /// Pause hotkey: flips `enabled` and persists it off the tap thread.
    pub fn toggle_pause(self: &Arc<Self>) {
        if self.update(|s| s.enabled = !s.enabled).is_ok() {
            let inner = self.clone();
            thread::spawn(move || inner.session.save(true));
        }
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
        let (mut found, mut layout_err) = (None, None);
        let (session, mut warnings) = Session::load_with(store_dir, |s| {
            let r = Sources::find(s).and_then(|(src, notes)| {
                let km = src.keymap()?;
                found = Some((src, notes));
                Ok(km)
            });
            r.map_err(|e| std::io::Error::other(layout_err.insert(e).clone()))
        })
        .map_err(|e| {
            layout_err
                .take()
                .map_or(ServiceError::Store(e), ServiceError::Layout)
        })?;
        let (sources, notes) = found.expect("set when the key map was built");
        warnings.extend(notes);
        let s = session.settings();
        let inner = Arc::new(Inner {
            hotkeys: Mutex::new(Hotkeys::from_settings(&s)),
            session,
            sources,
            layout: AtomicU8::new(NO_LAYOUT),
            switch_target: AtomicU8::new(NO_LAYOUT),
            listener: RwLock::new(None),
            selecting: AtomicBool::new(false),
        });
        inner.refresh_layout();
        let (run_loop, tap) = tap::spawn(inner.clone())?;
        let (stop_saver, rx) = mpsc::channel::<()>();
        let i = inner.clone();
        let saver = thread::spawn(move || {
            while rx.recv_timeout(SAVE_EVERY) == Err(RecvTimeoutError::Timeout) {
                // A failed write is retried next time (save_failed).
                let _ = i.session.save(false);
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
            warnings,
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

    /// TIS id of the layout used for `lang`, if `lang` is active.
    pub fn layout_id(&self, lang: Lang) -> Option<&str> {
        self.inner.sources.get(lang).map(|s| s.id.as_str())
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
        self.inner.session.engine().on_reset();
        self.inner.session.save(false)
    }

    pub fn settings(&self) -> Settings {
        self.inner.session.settings()
    }

    /// Applies `f` to the settings, the engine and the hotkeys and writes them to disk.
    /// Settings that fail `Settings::validate` are refused and nothing changes.
    pub fn update(&self, f: impl FnOnce(&mut Settings)) -> Result<(), session::Error> {
        self.inner.update(f)?;
        Ok(self.inner.session.save(true)?)
    }

    /// Settings, engine, user lists, import and export. Change settings only through
    /// `Service::update`: `Session::update` alone skips the hotkeys, the key delay and the save.
    pub fn session(&self) -> &Session {
        &self.inner.session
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
