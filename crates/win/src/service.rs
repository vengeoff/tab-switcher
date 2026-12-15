//! `Service`: loads the store, builds the engine, runs the keyboard hook and the injection
//! worker, saves user data.

use crate::focus;
use crate::hook::{self, Input};
use crate::inject::{self, REPLAY, Replay, Step, Stroke, TAG, Verdict};
use crate::keycodes::{self, Mods, VK_LSHIFT, VK_RSHIFT};
use crate::layouts::{self, Layouts};
use crate::secure::{self, Uia};
use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tabswitcher_core::engine::{Action, KeyInput};
use tabswitcher_core::hotkey::{CMD, CTRL, Command, DoubleShift, Hotkeys, OPT, SHIFT};
use tabswitcher_core::layout::Lang;
use tabswitcher_core::session::{self, Session, lock};
use tabswitcher_core::settings::Settings;
use tabswitcher_core::store::Store;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetKeyState, VK_CAPITAL};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, LLKHF_INJECTED, PostMessageW,
    WM_INPUTLANGCHANGEREQUEST,
};

const SAVE_EVERY: Duration = Duration::from_secs(30);
/// How long a layout switch may take before it counts as refused by the window.
const SWITCH_WAIT: Duration = Duration::from_millis(100);
const VK_PACKET: u16 = 0xE7;
/// IME composition key.
const VK_PROCESSKEY: u16 = 0xE5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// A switch (automatic or convert-last) replaced `from` with `to`, now typed in `lang`.
    Switched {
        from: String,
        to: String,
        lang: Lang,
    },
    /// The focused window's layout became one of the active layouts.
    Layout(Lang),
    Paused(bool),
    /// The focused window ignored the layout switch; the text was replaced anyway.
    SwitchFailed,
    /// The foreground window runs elevated: the engine is paused there (no `uiAccess`).
    Elevated(bool),
    /// Low-confidence hint: the word just finished may belong in layout `Lang` (Task 29).
    Hint(Lang),
}

#[derive(Debug)]
pub enum ServiceError {
    /// A required keyboard layout is missing or unreadable.
    Layout(String),
    Store(std::io::Error),
    Hook(String),
}

impl std::fmt::Display for ServiceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ServiceError::Layout(m) | ServiceError::Hook(m) => f.write_str(m),
            ServiceError::Store(e) => write!(f, "cannot load user data: {e}"),
        }
    }
}

impl std::error::Error for ServiceError {}

/// Called on the hook thread or the worker; must return quickly. See `Service::set_listener`.
pub type Listener = Box<dyn Fn(Event) + Send + Sync>;

struct Trigger {
    /// The swallowed key-down, for `Step::Original`.
    stroke: Stroke,
    keycode: u16,
    /// Shift held and Caps Lock on: the repost folds them for the new layout.
    shift: bool,
    caps: bool,
}

enum Job {
    Replace {
        action: Action,
        /// Layout the replaced text was typed in.
        before: Option<Lang>,
        /// None for convert-last (a hotkey).
        trigger: Option<Trigger>,
        /// Pause between strokes for the app in front (`Engine::key_delay_us`).
        delay_us: u32,
        /// Modifiers held at the trigger, per the hook: released around the replacement.
        mods: Mods,
    },
    /// Send the held keys.
    Replay,
    /// See `inject::mask`.
    Mask,
    Stop,
}

/// State shared by the service, the hook thread, the worker and the saver.
/// Lock order: hotkeys, then the session (settings, engine, user); `replay` alone.
pub(crate) struct Inner {
    session: Session,
    hotkeys: Mutex<Hotkeys>,
    layouts: Layouts,
    replay: Mutex<Replay>,
    jobs: mpsc::Sender<Job>,
    listener: RwLock<Option<Listener>>,
    /// UI Automation: the focused element is a password field.
    password: Arc<AtomicBool>,
    t0: Instant,
}

impl Inner {
    fn now(&self) -> u64 {
        self.t0.elapsed().as_millis() as u64
    }

    fn send(&self, job: Job) {
        let _ = self.jobs.send(job);
    }

    fn emit(&self, e: Event) {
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

    /// Pause hotkey: flips `enabled` and persists it off the hook thread.
    fn toggle_pause(self: &Arc<Self>) {
        if self.update(|s| s.enabled = !s.enabled).is_ok() {
            let inner = self.clone();
            thread::spawn(move || inner.session.save(true));
        }
    }

    /// The worker: carries out replacements, then replays the keys held meanwhile.
    fn work(&self, rx: mpsc::Receiver<Job>) {
        for job in rx {
            let done = !matches!(job, Job::Replay);
            match job {
                Job::Stop => break,
                Job::Mask => {
                    inject::send(&inject::mask(), TAG);
                    continue;
                }
                Job::Replay => {}
                Job::Replace {
                    action,
                    before,
                    trigger,
                    delay_us,
                    mods,
                } => {
                    // A panic (in the listener too) must not leave the hook holding keys forever.
                    let sent = panic::catch_unwind(AssertUnwindSafe(|| {
                        self.replace(action, before, trigger, delay_us, mods)
                    }));
                    if !matches!(sent, Ok(true)) {
                        self.lost();
                    }
                }
            }
            let held = lock(&self.replay).take(self.now(), done);
            if !self.replay(&held) {
                self.lost();
            }
        }
    }

    /// Sends the held keys back; false if not all went out. Then their modifier key-ups are
    /// retried alone, or a modifier the user let go stays down system-wide.
    fn replay(&self, held: &[Stroke]) -> bool {
        if inject::send(held, REPLAY) {
            return true;
        }
        lock(&self.replay).abort();
        inject::send(&inject::modifier_ups(held), REPLAY);
        false
    }

    /// `SendInput` fell short (an elevated window came to the front, the desktop switched): what
    /// is on screen is unknown.
    fn lost(&self) {
        eprintln!("tabswitcher: input blocked, text not replaced");
        self.session.engine().on_reset();
    }

    /// False if the strokes did not all go out.
    fn replace(
        &self,
        action: Action,
        before: Option<Lang>,
        trigger: Option<Trigger>,
        delay_us: u32,
        mods: Mods,
    ) -> bool {
        let Action::Replace {
            delete,
            insert,
            switch_to,
            repost,
        } = action
        else {
            return true;
        };
        let km = self.session.keymap();
        let layout = switch_to.or(before).unwrap_or(Lang::En);
        let mut steps = inject::plan(
            delete,
            &insert,
            trigger.as_ref().filter(|_| repost).map(|t| {
                let shift = keycodes::shift_for(km, layout, t.keycode, t.shift, t.caps);
                (t.keycode, shift, false)
            }),
            layout,
            km,
            inject::MAX_UNITS,
        );
        // The trigger was swallowed so it cannot overtake the replacement: give it back, last,
        // under the modifiers it was typed with.
        let original = !repost || steps.last() == Some(&Step::Original);
        steps.retain(|s| *s != Step::Original);
        // From the hook's state, not `GetAsyncKeyState`: the double-Shift key-up may not have
        // reached the system yet, and a Shift put back down would stick. The user's modifier
        // key-ups meanwhile are held and replayed after the restore.
        // shortcut: a key-up bypassing a full queue (QUEUE) or a BUSY_MS timeout lands before
        // the restore and leaves the modifier down until pressed again; track it if seen.
        // Also requiring the async state keeps a missed key-up in `mods` from being restored.
        let (up, restore) =
            inject::release(|vk| mods.has(vk) && unsafe { GetAsyncKeyState(vk.into()) } < 0);
        let mut strokes = up;
        strokes.extend(inject::strokes(&steps, None));
        strokes.extend(restore);
        strokes.extend(trigger.filter(|_| original).map(|t| t.stroke));
        let sent = match delay_us {
            0 => inject::send(&strokes, TAG),
            us => strokes.iter().all(|s| {
                let ok = inject::send(&[*s], TAG);
                thread::sleep(Duration::from_micros(us.into()));
                ok
            }),
        };
        if !sent {
            return false;
        }
        let Some(l) = switch_to else {
            return true;
        };
        self.switch(l);
        // The text replaced was typed in the layout before the switch.
        let from_lang = before
            .filter(|&b| b != l)
            .or_else(|| km.langs().iter().copied().find(|&x| x != l))
            .unwrap_or(l);
        let from = km.convert(&insert, l, from_lang);
        self.emit(Event::Switched {
            from,
            to: insert,
            lang: l,
        });
        true
    }

    /// Asks the focused window for layout `l` and waits until it reports it. The hook holds the
    /// user's keys meanwhile, so they reach the window in the new layout.
    fn switch(&self, l: Lang) {
        let (Some(hkl), Some(hwnd)) = (self.layouts.hkl(l), layouts::focus_window()) else {
            return;
        };
        // SAFETY: plain message post; a stale window just fails.
        let _ = unsafe {
            PostMessageW(
                Some(hwnd),
                WM_INPUTLANGCHANGEREQUEST,
                WPARAM(0),
                LPARAM(hkl.0 as isize),
            )
        };
        let t = Instant::now();
        while self.layouts.current() != Some(l) {
            if t.elapsed() > SWITCH_WAIT {
                self.emit(Event::SwitchFailed);
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }
}

/// What the hook does with an event it processed.
enum Out {
    Pass,
    Swallow,
    /// Hand `Job` to the worker; swallow the event if true (never a modifier: it would stick).
    Job(Job, bool),
}

/// Hook-thread state.
struct Keys {
    inner: Arc<Inner>,
    mods: Mods,
    /// Non-modifier VKs held down, to tell autorepeat from a new press.
    pressed: [u64; 4],
    double: DoubleShift,
    app: String,
    /// The foreground app runs elevated.
    elevated: bool,
    /// One of our own windows is in front.
    own: bool,
    /// Last focused window and whether it is a classic password Edit.
    focus: (isize, bool),
    /// Last layout seen, for `Event::Layout`.
    layout: Option<Lang>,
}

impl Keys {
    fn handle(&mut self, input: Input) -> bool {
        match input {
            Input::Key(kb, down) => self.key(&kb, down),
            Input::Mouse => {
                // The caret may have moved.
                self.reset();
                false
            }
            Input::Foreground(hwnd) => {
                self.foreground(hwnd);
                self.resync(false);
                false
            }
            Input::Resync(caps) => {
                self.resync(caps);
                self.reset();
                false
            }
            Input::Tick => {
                let now = self.inner.now();
                self.expire(now);
                if lock(&self.inner.replay).due(now) {
                    self.inner.send(Job::Replay);
                }
                false
            }
        }
    }

    /// The worker is stuck past BUSY_MS: give the held keys back from here.
    fn expire(&mut self, now: u64) {
        if lock(&self.inner.replay).expire(now) {
            eprintln!("tabswitcher: replacement timed out");
            self.reset();
            let held = lock(&self.inner.replay).take(now, true);
            self.inner.replay(&held);
        }
    }

    fn reset(&mut self) {
        self.double.interrupt();
        self.inner.session.engine().on_reset();
    }

    /// A password field has focus: reset, and the word waiting to be learned is dropped.
    fn reset_secure(&mut self) {
        self.double.interrupt();
        self.inner.session.engine().on_secure();
    }

    /// The hook misses input on the secure desktop (Win+L, Ctrl+Alt+Del, UAC) and in elevated
    /// windows: take the modifier state from the system. Not while our own events are in
    /// flight, which the system state already counts. `caps`: read the Caps Lock toggle too;
    /// `GetKeyState` on the hook thread may lag, so only at start and on a desktop switch.
    fn resync(&mut self, caps: bool) {
        if !lock(&self.inner.replay).idle() {
            return;
        }
        // SAFETY: plain queries.
        let caps = caps.then(|| unsafe { GetKeyState(VK_CAPITAL.0.into()) } & 1 != 0);
        self.mods
            .sync(|vk| unsafe { GetAsyncKeyState(vk.into()) } < 0, caps);
        self.pressed = [0; 4];
        self.double.interrupt();
    }

    /// Tracks a non-modifier key; true if it was already down (autorepeat).
    fn press(&mut self, vk: u16, down: bool) -> bool {
        let bit = 1u64 << (vk & 63);
        let slot = &mut self.pressed[(vk as usize >> 6) & 3];
        let was = *slot & bit != 0;
        if down {
            *slot |= bit;
        } else {
            *slot &= !bit;
        }
        was
    }

    fn key(&mut self, kb: &KBDLLHOOKSTRUCT, down: bool) -> bool {
        let vk = kb.vkCode as u16;
        // Only injected events may carry our tags; a forged `dwExtraInfo` is a real key.
        let injected = kb.flags.0 & LLKHF_INJECTED.0 != 0;
        if injected && kb.dwExtraInfo == TAG {
            return false;
        }
        let replayed = injected && kb.dwExtraInfo == REPLAY;
        if injected && !replayed {
            // Someone else's SendInput (on-screen keyboard, remapper, VK_PACKET): what reaches
            // the app is unknown, but its modifiers count.
            self.mods.key(vk, down);
            if down {
                self.reset();
            }
            return false;
        }
        let now = self.inner.now();
        self.expire(now);
        let stroke = Stroke::from_hook(vk, kb.scanCode as u16, kb.flags.0);
        let verdict = lock(&self.inner.replay).event(stroke, replayed, now);
        let replay = match verdict {
            Verdict::Hold { replay } => {
                if replay {
                    self.inner.send(Job::Replay);
                }
                return true;
            }
            Verdict::Bypass { replay } => {
                if self.mods.key(vk, down).is_none() {
                    self.press(vk, down);
                }
                self.reset();
                if replay {
                    self.inner.send(Job::Replay);
                }
                return false;
            }
            Verdict::Process { replay } => replay,
        };
        match self.process(kb, down, stroke) {
            Out::Job(job, swallow) => {
                lock(&self.inner.replay).begin(now);
                self.inner.send(job);
                swallow
            }
            out => {
                if replay {
                    self.inner.send(Job::Replay);
                }
                matches!(out, Out::Swallow)
            }
        }
    }

    fn process(&mut self, kb: &KBDLLHOOKSTRUCT, down: bool, stroke: Stroke) -> Out {
        let vk = kb.vkCode as u16;
        if let Some(changed) = self.mods.key(vk, down) {
            if !changed {
                return Out::Pass;
            }
            let fired = if matches!(vk, VK_LSHIFT | VK_RSHIFT) && self.mods.bits() & !SHIFT == 0 {
                self.double.shift(down, self.inner.now())
            } else {
                self.double.interrupt();
                false
            };
            if !fired {
                return Out::Pass;
            }
            let secure = self.secure();
            let cmd = lock(&self.inner.hotkeys).double_shift(secure);
            return match cmd {
                Some(cmd) => match self.command(cmd, 0) {
                    Out::Job(j, _) => Out::Job(j, false),
                    _ => Out::Pass,
                },
                None => {
                    if secure {
                        self.reset_secure();
                    }
                    Out::Pass
                }
            };
        }
        let repeat = self.press(vk, down);
        if !down {
            return Out::Pass;
        }
        self.double.interrupt();
        if matches!(vk, VK_PACKET | VK_PROCESSKEY) {
            self.reset();
            return Out::Pass;
        }
        let ext = kb.flags.0 & LLKHF_EXTENDED.0 != 0 || keycodes::is_nav(vk);
        let Some(keycode) = keycodes::scan_to_kvk(kb.scanCode as u16, ext) else {
            self.reset();
            return Out::Pass;
        };
        let m = self.mods.bits();
        let secure = self.secure();
        let hotkey = lock(&self.inner.hotkeys).combo(m, keycode, secure);
        if let Some(cmd) = hotkey {
            return if repeat {
                Out::Swallow
            } else {
                self.command(cmd, m)
            };
        }
        if secure {
            self.reset_secure();
            return Out::Pass;
        }
        let Some(layout) = self.layout() else {
            self.reset();
            return Out::Pass;
        };
        let shift = m & SHIFT != 0;
        let caps = self.mods.caps;
        let k = KeyInput {
            keycode,
            shift: keycodes::shift_for(self.inner.session.keymap(), layout, keycode, shift, caps),
            caps: false,
            cmd: m & CMD != 0,
            ctrl: m & CTRL != 0,
            opt: m & OPT != 0,
        };
        let action = self.inner.session.engine().on_key(k, layout, &self.app);
        if let Action::Hint(l) = action {
            // The hint keeps the text: the key goes through.
            self.inner.emit(Event::Hint(l));
            return Out::Pass;
        }
        if action == Action::None {
            return Out::Pass;
        }
        Out::Job(
            Job::Replace {
                action,
                before: Some(layout),
                trigger: Some(Trigger {
                    stroke,
                    keycode,
                    shift,
                    caps,
                }),
                delay_us: self.delay_us(),
                mods: self.mods,
            },
            true,
        )
    }

    fn delay_us(&self) -> u32 {
        self.inner.session.engine().key_delay_us(&self.app)
    }

    /// The focused window's layout, if it is one of the active set.
    fn layout(&mut self) -> Option<Lang> {
        let l = self.inner.layouts.current();
        if l != self.layout {
            self.layout = l;
            if let Some(l) = l {
                self.inner.emit(Event::Layout(l));
            }
        }
        l
    }

    /// A new app (or window of it) came to the front.
    fn foreground(&mut self, hwnd: HWND) {
        let app = focus::app(hwnd);
        if app.name != self.app {
            self.reset();
            self.app = app.name;
        }
        self.own = app.own;
        if app.elevated != self.elevated {
            self.elevated = app.elevated;
            self.reset();
            self.inner.emit(Event::Elevated(app.elevated));
        }
    }

    /// A password field has focus, an elevated window (our input cannot reach it) or one of our
    /// own windows: only the Pause hotkey works.
    fn secure(&mut self) -> bool {
        if self.elevated || self.own || self.inner.password.load(Relaxed) {
            return true;
        }
        let Some(hwnd) = layouts::focus_window() else {
            return false;
        };
        if self.focus.0 != hwnd.0 as isize {
            self.focus = (hwnd.0 as isize, secure::edit_password(hwnd));
        }
        self.focus.1
    }

    /// `m`: the modifiers held; a swallowed Alt or Win combination needs a mask key.
    fn command(&mut self, cmd: Command, m: u8) -> Out {
        if m & (OPT | CMD) != 0 {
            self.inner.send(Job::Mask);
        }
        match cmd {
            Command::ConvertLast => {
                let Some(layout) = self.layout() else {
                    return Out::Swallow;
                };
                let action = self.inner.session.engine().on_convert_last(layout);
                if action == Action::None {
                    return Out::Swallow;
                }
                Out::Job(
                    Job::Replace {
                        action,
                        before: Some(layout),
                        trigger: None,
                        delay_us: self.delay_us(),
                        mods: self.mods,
                    },
                    true,
                )
            }
            Command::Pause => {
                self.inner.toggle_pause();
                Out::Swallow
            }
            // TODO: convert selection, transliterate, toggle case need a clipboard path
            // (not in Tasks 40–42); the keys are swallowed and do nothing for now.
            _ => {
                self.reset();
                Out::Swallow
            }
        }
    }
}

struct Threads {
    hook: hook::Thread,
    uia: Option<Uia>,
    worker: JoinHandle<()>,
    stop_saver: mpsc::Sender<()>,
    saver: JoinHandle<()>,
}

pub struct Service {
    inner: Arc<Inner>,
    threads: Mutex<Option<Threads>>,
    warnings: Vec<String>,
}

impl Service {
    /// Loads user data from `store_dir`, builds the key map from the installed layouts and
    /// starts the keyboard hook, the injection worker and the saver (every 30 s and on stop).
    pub fn start(store_dir: PathBuf) -> Result<Service, ServiceError> {
        // The layouts depend on the settings, the session on the key map: read the settings first.
        let data = Store::new(store_dir.clone())
            .load()
            .map_err(ServiceError::Store)?;
        let layouts = Layouts::find(&data.settings).map_err(ServiceError::Layout)?;
        let keymap = layouts.keymap().map_err(ServiceError::Layout)?;
        let (session, mut warnings) =
            Session::load(store_dir, keymap).map_err(ServiceError::Store)?;
        for w in data.warnings {
            if !warnings.contains(&w) {
                warnings.push(w);
            }
        }
        let s = session.settings();
        let (jobs, rx) = mpsc::channel();
        let inner = Arc::new(Inner {
            hotkeys: Mutex::new(Hotkeys::from_settings(&s)),
            session,
            layouts,
            replay: Mutex::new(Replay::default()),
            jobs,
            listener: RwLock::new(None),
            password: Arc::new(AtomicBool::new(false)),
            t0: Instant::now(),
        });
        let i = inner.clone();
        let worker = thread::Builder::new()
            .name("tabswitcher-inject".into())
            .spawn(move || i.work(rx))
            .map_err(|e| ServiceError::Hook(e.to_string()))?;
        let mut keys = Keys {
            inner: inner.clone(),
            mods: Mods::default(),
            pressed: [0; 4],
            double: DoubleShift::default(),
            app: String::new(),
            elevated: false,
            own: false,
            focus: (0, false),
            layout: None,
        };
        // SAFETY: plain getter.
        keys.foreground(unsafe { GetForegroundWindow() });
        // The state at start; the hook tracks it from then on.
        keys.resync(true);
        let hook = match hook::spawn(Box::new(move |input| keys.handle(input))) {
            Ok(h) => h,
            Err(e) => {
                inner.send(Job::Stop);
                let _ = worker.join();
                return Err(ServiceError::Hook(e));
            }
        };
        let (stop_saver, rx) = mpsc::channel::<()>();
        let i = inner.clone();
        let uia = s
            .browser_passwords
            .then(|| Uia::start(inner.password.clone()))
            .flatten();
        let saver = thread::spawn(move || {
            while rx.recv_timeout(SAVE_EVERY) == Err(RecvTimeoutError::Timeout) {
                // A failed write is retried next time (save_failed).
                let _ = i.session.save(false);
            }
        });
        Ok(Service {
            inner,
            threads: Mutex::new(Some(Threads {
                hook,
                uia,
                worker,
                stop_saver,
                saver,
            })),
            warnings,
        })
    }

    /// The focused window's layout, if it is one of the active layouts.
    pub fn layout(&self) -> Option<Lang> {
        self.inner.layouts.current()
    }

    /// Skipped-row and first-run notes from loading the store, for the UI.
    pub fn warnings(&self) -> &[String] {
        &self.warnings
    }

    /// Stops the hook, the worker and the saver, then saves. Idempotent; also run on drop.
    pub fn stop(&self) -> std::io::Result<()> {
        if let Some(Threads {
            hook,
            uia,
            worker,
            stop_saver,
            saver,
        }) = lock(&self.threads).take()
        {
            hook.stop();
            if let Some(u) = uia {
                u.stop();
            }
            self.inner.send(Job::Stop);
            let _ = worker.join();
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
        let on = self.inner.session.settings().browser_passwords;
        if let Some(t) = lock(&self.threads).as_mut()
            && t.uia.is_some() != on
        {
            match t.uia.take() {
                Some(u) => {
                    u.stop();
                    self.inner.password.store(false, Relaxed);
                }
                None => t.uia = Uia::start(self.inner.password.clone()),
            }
        }
        Ok(self.inner.session.save(true)?)
    }

    /// Settings, engine, user lists, import and export. Change settings only through
    /// `Service::update`: `Session::update` alone skips the hotkeys, the key delay and the save.
    pub fn session(&self) -> &Session {
        &self.inner.session
    }

    /// Sets the event listener. It runs inside the keyboard hook (`Layout`, `Paused`) or on the
    /// injection worker (`Switched`, `SwitchFailed`): it must return quickly, must not wait on
    /// another thread and must not call `set_listener` (deadlock on the listener lock).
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
