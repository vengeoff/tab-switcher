//! The event tap thread: feeds key-downs to the engine, runs hotkeys, carries out actions.

use crate::hotkey::{CMD, CTRL, Command, DoubleShift, OPT, SHIFT};
use crate::input_source::{kTISNotifySelectedKeyboardInputSourceChanged, main_async};
use crate::service::{Event, Inner, ServiceError, lock};
use crate::{inject, selection};
use core_foundation::base::TCFType;
use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes};
use core_foundation::string::CFStringRef;
use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement,
    CGEventTapProxy, CGEventType, CallbackResult, EventField,
};
use objc2::rc::autoreleasepool;
use objc2_app_kit::NSWorkspace;
use std::cell::RefCell;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicPtr, Ordering::Relaxed};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::Instant;
use tabswitcher_core::engine::{Action, KeyInput};
use tabswitcher_core::layout::{KeyMap, Lang};
use tabswitcher_core::text;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> u8;
}

type NotificationCallback =
    extern "C" fn(*mut c_void, *mut c_void, CFStringRef, *const c_void, *const c_void);

unsafe extern "C" {
    fn CGEventTapEnable(tap: *mut c_void, enable: bool);
    fn CFNotificationCenterGetDistributedCenter() -> *mut c_void;
    fn CFNotificationCenterAddObserver(
        center: *mut c_void,
        observer: *const c_void,
        callback: NotificationCallback,
        name: CFStringRef,
        object: *const c_void,
        suspension_behavior: isize,
    );
    fn CFNotificationCenterRemoveEveryObserver(center: *mut c_void, observer: *const c_void);
}

const DELIVER_IMMEDIATELY: isize = 4;
const LEFT_SHIFT: u16 = 56;
const RIGHT_SHIFT: u16 = 60;

/// Tap-thread state.
struct State {
    double: DoubleShift,
    /// Frontmost app bundle id, refreshed on the reset paths only.
    app: String,
    /// A reset path ran: the app may activate only after it (⌘Tab, Dock click), so the next
    /// plain key refreshes once more.
    stale: bool,
    t0: Instant,
}

/// Starts the tap thread; returns its run loop (for stopping) once the tap is live.
pub(crate) fn spawn(inner: Arc<Inner>) -> Result<(CFRunLoop, JoinHandle<()>), ServiceError> {
    let (tx, rx) = mpsc::channel();
    let h = thread::Builder::new()
        .name("tabswitcher-tap".into())
        .spawn(move || run(inner, tx))
        .map_err(|_| ServiceError::Tap)?;
    match rx.recv() {
        Ok(rl) => Ok((rl, h)),
        Err(_) => {
            let _ = h.join();
            Err(ServiceError::Tap)
        }
    }
}

fn run(inner: Arc<Inner>, ready: mpsc::Sender<CFRunLoop>) {
    let port = Arc::new(AtomicPtr::new(std::ptr::null_mut()));
    let st = RefCell::new(State {
        double: DoubleShift::default(),
        app: frontmost_app(),
        stale: false,
        t0: Instant::now(),
    });
    let (i, p) = (inner.clone(), port.clone());
    let Ok(tap) = CGEventTap::new(
        CGEventTapLocation::Session,
        CGEventTapPlacement::HeadInsertEventTap,
        CGEventTapOptions::Default,
        vec![
            CGEventType::KeyDown,
            CGEventType::FlagsChanged,
            CGEventType::LeftMouseDown,
            CGEventType::RightMouseDown,
            CGEventType::OtherMouseDown,
        ],
        // A panic must not unwind into CoreGraphics (abort): pass the event through instead.
        move |proxy, ty, ev| {
            #[cfg(feature = "perf")]
            let t = Instant::now();
            let r = catch_unwind(AssertUnwindSafe(|| callback(&i, &st, &p, proxy, ty, ev)))
                .unwrap_or(CallbackResult::Keep);
            #[cfg(feature = "perf")]
            perf::record(t.elapsed());
            r
        },
    ) else {
        return;
    };
    port.store(
        tap.mach_port().as_concrete_TypeRef() as *mut c_void,
        Relaxed,
    );
    let Ok(src) = tap.mach_port().create_runloop_source(0) else {
        return;
    };
    let rl = CFRunLoop::get_current();
    // SAFETY: reading a CF constant.
    rl.add_source(&src, unsafe { kCFRunLoopCommonModes });
    tap.enable();
    // Owned reference for the observer, released after it is removed (below).
    let observer = Arc::into_raw(inner) as *const c_void;
    // SAFETY: plain getter of the shared center.
    let center = unsafe { CFNotificationCenterGetDistributedCenter() };
    // Delivered on the main run loop (checked on macOS 26), not this one.
    // SAFETY: valid center, callback and framework constant name; `observer` is an owned Arc.
    unsafe {
        CFNotificationCenterAddObserver(
            center,
            observer,
            on_source_changed,
            kTISNotifySelectedKeyboardInputSourceChanged,
            std::ptr::null(),
            DELIVER_IMMEDIATELY,
        );
    }
    if ready.send(rl).is_ok() {
        CFRunLoop::run_current();
    }
    #[cfg(feature = "perf")]
    perf::report();
    // SAFETY: same center and observer as registered above.
    unsafe { CFNotificationCenterRemoveEveryObserver(center, observer) };
    // Release on the main queue: a callback already running there (when `stop` is called off
    // main) finishes before the reference goes away.
    extern "C" fn release(ctx: *mut c_void) {
        // SAFETY: the Arc leaked for the observer above, reclaimed exactly once.
        drop(unsafe { Arc::from_raw(ctx as *const Inner) });
    }
    main_async(observer as *mut c_void, release);
}

extern "C" fn on_source_changed(
    _center: *mut c_void,
    observer: *mut c_void,
    _name: CFStringRef,
    _object: *const c_void,
    _info: *const c_void,
) {
    // SAFETY: `observer` is the Arc leaked in `run`; it is released on the main queue (this
    // thread) only after the observer is removed, so it is alive here.
    let inner = unsafe { &*(observer as *const Inner) };
    // On the main thread, where TIS calls belong. A panic (e.g. in the listener) must not
    // unwind into CoreFoundation.
    let _ = catch_unwind(AssertUnwindSafe(|| inner.refresh_layout()));
}

fn frontmost_app() -> String {
    autoreleasepool(|_| {
        NSWorkspace::sharedWorkspace()
            .frontmostApplication()
            .and_then(|a| a.bundleIdentifier())
            .map(|s| s.to_string())
            .unwrap_or_default()
    })
}

fn keycode(ev: &CGEvent) -> u16 {
    ev.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE) as u16
}

fn mods(fl: CGEventFlags) -> u8 {
    [
        (CGEventFlags::CGEventFlagShift, SHIFT),
        (CGEventFlags::CGEventFlagControl, CTRL),
        (CGEventFlags::CGEventFlagAlternate, OPT),
        (CGEventFlags::CGEventFlagCommand, CMD),
    ]
    .into_iter()
    .filter(|&(f, _)| fl.contains(f))
    .fold(0, |m, (_, b)| m | b)
}

fn callback(
    inner: &Arc<Inner>,
    st: &RefCell<State>,
    port: &AtomicPtr<c_void>,
    proxy: CGEventTapProxy,
    ty: CGEventType,
    ev: &CGEvent,
) -> CallbackResult {
    if let CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput = ty {
        // SAFETY: the port of the live tap that delivered this event.
        unsafe { CGEventTapEnable(port.load(Relaxed), true) };
        return CallbackResult::Keep;
    }
    if ev.get_integer_value_field(EventField::EVENT_SOURCE_USER_DATA) == inject::TAG {
        return CallbackResult::Keep;
    }
    let st = &mut *st.borrow_mut();
    match ty {
        CGEventType::KeyDown => key_down(inner, st, proxy, ev),
        CGEventType::FlagsChanged => {
            flags_changed(inner, st, proxy, ev);
            CallbackResult::Keep
        }
        _ => {
            // Mouse down: the caret may have moved.
            st.double.interrupt();
            refresh(inner, st, true);
            inner.session.engine().on_reset();
            CallbackResult::Keep
        }
    }
}

/// Re-reads the frontmost app (resetting the engine if it changed) and the layout.
/// `again`: called from a reset path, so refresh once more on the next plain key.
fn refresh(inner: &Arc<Inner>, st: &mut State, again: bool) {
    st.stale = again;
    // The layout is re-read below; a stuck flag must not keep retyping keys.
    inner.clear_switch();
    let app = frontmost_app();
    if app != st.app {
        inner.session.engine().on_reset();
        st.app = app;
    }
    inner.refresh_layout_async();
}

fn key_down(
    inner: &Arc<Inner>,
    st: &mut State,
    proxy: CGEventTapProxy,
    ev: &CGEvent,
) -> CallbackResult {
    st.double.interrupt();
    let keycode = keycode(ev);
    let fl = ev.get_flags();
    let m = mods(fl);
    let secure = secure_input();
    let hotkey = lock(&inner.hotkeys).combo(m, keycode, secure);
    if let Some(cmd) = hotkey {
        if ev.get_integer_value_field(EventField::KEYBOARD_EVENT_AUTOREPEAT) == 0 {
            command(inner, cmd, proxy, &st.app);
        }
        return CallbackResult::Drop;
    }
    if secure {
        inner.session.engine().on_reset();
        return CallbackResult::Keep;
    }
    let k = KeyInput {
        keycode,
        shift: m & SHIFT != 0,
        caps: fl.contains(CGEventFlags::CGEventFlagAlphaShift),
        cmd: m & CMD != 0,
        ctrl: m & CTRL != 0,
        opt: m & OPT != 0,
    };
    if k.cmd || k.ctrl || st.stale {
        refresh(inner, st, k.cmd || k.ctrl);
    }
    let Some(layout) = inner.layout() else {
        inner.session.engine().on_reset();
        return CallbackResult::Keep;
    };
    let mut action = inner.session.engine().on_key(k, layout, &st.app);
    if let Action::Hint(l) = action {
        inner.emit(Event::Hint(l));
        action = Action::None;
    }
    if action == Action::None
        && inner.switch_pending()
        && retype(&k, layout, inner.session.keymap())
    {
        let steps = inject::plan(
            0,
            "",
            Some((keycode, k.shift, k.caps)),
            layout,
            inner.session.keymap(),
            inject::MAX_UNITS,
        );
        let delay = inner.session.engine().key_delay_us(&st.app);
        inject::post(&steps, Some(proxy), None, delay);
        return CallbackResult::Drop;
    }
    perform(inner, action, proxy, Some(ev), &st.app)
}

/// Right after an automatic switch the system may still type in the old layout: a key that
/// types a letter (in any active layout) is retyped as its char in the cached `layout`.
fn retype(k: &KeyInput, layout: Lang, km: &KeyMap) -> bool {
    !(k.cmd || k.ctrl || k.opt)
        && km.char_for(layout, k.keycode, k.shift).is_some()
        && km.langs().iter().any(|&l| {
            km.char_for(l, k.keycode, k.shift)
                .is_some_and(char::is_alphabetic)
        })
}

fn flags_changed(inner: &Arc<Inner>, st: &mut State, proxy: CGEventTapProxy, ev: &CGEvent) {
    let fl = ev.get_flags();
    let fired = if matches!(keycode(ev), LEFT_SHIFT | RIGHT_SHIFT) && mods(fl) & !SHIFT == 0 {
        let t = st.t0.elapsed().as_millis() as u64;
        st.double
            .shift(fl.contains(CGEventFlags::CGEventFlagShift), t)
    } else {
        st.double.interrupt();
        false
    };
    if !fired {
        return;
    }
    let secure = secure_input();
    let cmd = lock(&inner.hotkeys).double_shift(secure);
    match cmd {
        Some(cmd) => command(inner, cmd, proxy, &st.app),
        None if secure => inner.session.engine().on_reset(),
        None => {}
    }
}

/// A password field (or another secure-input client) has focus.
fn secure_input() -> bool {
    // SAFETY: plain query, no arguments.
    unsafe { IsSecureEventInputEnabled() != 0 }
}

fn command(inner: &Arc<Inner>, cmd: Command, proxy: CGEventTapProxy, app: &str) {
    match cmd {
        Command::ConvertLast => {
            if let Some(layout) = inner.layout() {
                let a = inner.session.engine().on_convert_last(layout);
                perform(inner, a, proxy, None, app);
            }
        }
        Command::Pause => inner.toggle_pause(),
        _ => selection_command(inner, cmd, app),
    }
}

/// Carries out an engine action inside the callback. `original` is the triggering key-down,
/// None for convert-last. `app`: the frontmost app, for its key delay.
fn perform(
    inner: &Arc<Inner>,
    action: Action,
    proxy: CGEventTapProxy,
    original: Option<&CGEvent>,
    app: &str,
) -> CallbackResult {
    let Action::Replace {
        delete,
        insert,
        switch_to,
        repost,
    } = action
    else {
        return CallbackResult::Keep;
    };
    let before = inner.layout();
    let layout = switch_to.or(before).unwrap_or(Lang::En);
    if let Some(l) = switch_to {
        inner.switch_layout(l);
    }
    let trigger = original.filter(|_| repost).map(|e| {
        let fl = e.get_flags();
        (
            keycode(e),
            fl.contains(CGEventFlags::CGEventFlagShift),
            fl.contains(CGEventFlags::CGEventFlagAlphaShift),
        )
    });
    let steps = inject::plan(
        delete,
        &insert,
        trigger,
        layout,
        inner.session.keymap(),
        inject::MAX_UNITS,
    );
    let delay = inner.session.engine().key_delay_us(app);
    inject::post(&steps, Some(proxy), original, delay);
    if let Some(l) = switch_to {
        // The text replaced was typed in the layout before the switch.
        let from_lang = before
            .filter(|&b| b != l)
            .or_else(|| {
                inner
                    .session
                    .keymap()
                    .langs()
                    .iter()
                    .copied()
                    .find(|&x| x != l)
            })
            .unwrap_or(l);
        let from = inner.session.keymap().convert(&insert, l, from_lang);
        inner.emit(Event::Switched {
            from,
            to: insert,
            lang: l,
        });
    }
    if trigger.is_some() {
        CallbackResult::Drop
    } else {
        CallbackResult::Keep
    }
}

/// Convert selection / transliterate / toggle case on a worker thread (AX and ⌘C are slow).
/// A hotkey pressed while one is running is ignored.
fn selection_command(inner: &Arc<Inner>, cmd: Command, app: &str) {
    /// Ends the selection command on every path (panic, failed spawn included).
    struct Selecting(Arc<Inner>);
    impl Drop for Selecting {
        fn drop(&mut self) {
            self.0.session.engine().on_reset();
            self.0.selecting.store(false, Relaxed);
        }
    }
    if inner.selecting.swap(true, Relaxed) {
        return;
    }
    let delay = inner.session.engine().key_delay_us(app);
    let guard = Selecting(inner.clone());
    // A failed spawn drops the closure, and the guard with it.
    let _ = thread::Builder::new().spawn(move || {
        let guard = guard;
        let inner = &guard.0;
        let mut lang = None;
        selection::replace(
            |t| match cmd {
                Command::Transliterate => text::transliterate_ru_en(t),
                Command::ToggleCase => text::toggle_case(t),
                _ => {
                    let (s, l) = text::convert_selection(
                        inner.session.keymap(),
                        inner.session.detector(),
                        t,
                    );
                    lang = Some(l);
                    s
                }
            },
            delay,
        );
        if let Some(l) = lang {
            inner.switch_layout(l);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(keycode: u16) -> KeyInput {
        KeyInput {
            keycode,
            ..KeyInput::default()
        }
    }

    #[test]
    fn retypes_only_letter_keys_without_modifiers() {
        let km = KeyMap::us_russian();
        // `g` (5); `,` (43) is RU `б`, so it is retyped toward EN too.
        for (k, l) in [(5, Lang::Ru), (5, Lang::En), (43, Lang::En), (43, Lang::Ru)] {
            assert!(retype(&key(k), l, &km), "{k} {l:?}");
        }
        // Digit 1 (18), Space (49), Return (36): same in both layouts or not a char.
        for k in [18, 49, 36] {
            assert!(!retype(&key(k), Lang::Ru, &km), "{k}");
        }
        let cmd_g = KeyInput {
            cmd: true,
            ..key(5)
        };
        assert!(!retype(&cmd_g, Lang::Ru, &km));
        // What gets typed: the key's char in the cached layout, Shift and Caps Lock applied.
        let caps_g = (5, false, true);
        assert_eq!(
            inject::plan(0, "", Some(caps_g), Lang::Ru, &km, inject::MAX_UNITS),
            [inject::Step::Text("П".encode_utf16().collect())]
        );
    }
}

/// `--features perf`: callback durations in a fixed ring (no allocation in the callback),
/// summarized when the tap thread ends (`Service::stop`).
#[cfg(feature = "perf")]
mod perf {
    use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering::Relaxed};
    use std::time::Duration;

    const N: usize = 1024;
    static NS: [AtomicU32; N] = [const { AtomicU32::new(0) }; N];
    static COUNT: AtomicUsize = AtomicUsize::new(0);

    pub fn record(d: Duration) {
        let i = COUNT.fetch_add(1, Relaxed);
        NS[i % N].store(d.as_nanos().min(u32::MAX as u128) as u32, Relaxed);
    }

    pub fn report() {
        let total = COUNT.load(Relaxed);
        let mut v: Vec<u32> = NS[..total.min(N)].iter().map(|a| a.load(Relaxed)).collect();
        if v.is_empty() {
            eprintln!("tap callback: no events");
            return;
        }
        v.sort_unstable();
        let p = |q: f64| f64::from(v[((v.len() - 1) as f64 * q) as usize]) / 1000.0;
        eprintln!(
            "tap callback: {total} calls, last {} samples: p50={:.1}us p99={:.1}us max={:.1}us",
            v.len(),
            p(0.5),
            p(0.99),
            f64::from(v[v.len() - 1]) / 1000.0
        );
    }
}
