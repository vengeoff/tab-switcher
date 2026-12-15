//! The `WH_KEYBOARD_LL` hook on its own thread with a message loop, and its watchdog.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::Input::{
    GetRawInputData, HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTHEADER, RID_INPUT,
    RIDEV_INPUTSINK, RIM_TYPEMOUSE, RegisterRawInputDevices,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DestroyWindow, DispatchMessageW, EVENT_SYSTEM_DESKTOPSWITCH,
    EVENT_SYSTEM_FOREGROUND, GetForegroundWindow, GetMessageTime, GetMessageW, HC_ACTION, HHOOK,
    HWND_MESSAGE, KBDLLHOOKSTRUCT, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetTimer,
    SetWindowsHookExW, UnhookWindowsHookEx, WH_KEYBOARD_LL, WINDOW_EX_STYLE, WINDOW_STYLE,
    WINEVENT_OUTOFCONTEXT, WM_INPUT, WM_KEYDOWN, WM_QUIT, WM_SYSKEYDOWN, WM_TIMER,
};

/// Windows silently removes a hook that overran `LowLevelHooksTimeout`; checked this often.
const WATCHDOG_MS: u32 = 5000;
/// Input this much newer than the last key and mouse event we saw came past the hook.
const SLACK_MS: u32 = 1000;
/// `Input::Tick` period: a hold times out even when no key comes (`HOLD_MS`, `BUSY_MS`).
const TICK_MS: u32 = 250;
/// `usButtonFlags`: left, right, middle, X1, X2 down.
const BUTTONS_DOWN: u16 = 0x1 | 0x4 | 0x10 | 0x40 | 0x100;

pub enum Input {
    /// A key event; true = down.
    Key(KBDLLHOOKSTRUCT, bool),
    /// A mouse button went down (Raw Input).
    Mouse,
    /// A top-level window came to the foreground.
    Foreground(HWND),
    /// Input may have gone past the hook (desktop switch, hook reinstalled): rebuild the
    /// modifier state from the system. True: Caps Lock too (desktop switch only).
    Resync(bool),
    /// Timer: run the hold timeouts.
    Tick,
}

/// Runs on the hook thread for every input; returns true to swallow a key event. Must be quick:
/// all keyboard input in the session waits for it.
pub type Handler = Box<dyn FnMut(Input) -> bool + Send>;

thread_local! {
    static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
}

/// `time` of the last key event the hook saw.
static KB_TIME: AtomicU32 = AtomicU32::new(0);

pub struct Thread {
    tid: u32,
    handle: JoinHandle<()>,
}

/// Starts the hook thread; returns once the hook is installed.
pub fn spawn(handler: Handler) -> Result<Thread, String> {
    let (tx, rx) = mpsc::channel();
    let handle = thread::Builder::new()
        .name("tabswitcher-hook".into())
        .spawn(move || run(handler, tx))
        .map_err(|e| e.to_string())?;
    match rx.recv() {
        Ok(Ok(tid)) => Ok(Thread { tid, handle }),
        Ok(Err(e)) => {
            let _ = handle.join();
            Err(e)
        }
        Err(_) => {
            let _ = handle.join();
            Err("the keyboard hook thread exited".into())
        }
    }
}

impl Thread {
    /// Removes the hook and ends the thread.
    pub fn stop(self) {
        // SAFETY: plain message post; the thread's queue exists (created before `spawn` returned).
        let _ = unsafe { PostThreadMessageW(self.tid, WM_QUIT, WPARAM(0), LPARAM(0)) };
        let _ = self.handle.join();
    }
}

fn install() -> windows::core::Result<HHOOK> {
    // SAFETY: the module of this process; `proc` lives as long as the process.
    unsafe {
        let module = GetModuleHandleW(None)?;
        SetWindowsHookExW(WH_KEYBOARD_LL, Some(proc), Some(module.into()), 0)
    }
}

fn last_input() -> u32 {
    let mut lii = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    // SAFETY: `lii` is sized as declared.
    let _ = unsafe { GetLastInputInfo(&mut lii) };
    lii.dwTime
}

fn run(handler: Handler, ready: mpsc::Sender<Result<u32, String>>) {
    let mut msg = MSG::default();
    // SAFETY: plain calls on this thread; PeekMessage creates its message queue.
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
    }
    HANDLER.with(|h| *h.borrow_mut() = Some(handler));
    let mut hook = match install() {
        Ok(h) => h,
        Err(e) => {
            let _ = ready.send(Err(format!("cannot install the keyboard hook: {e}")));
            return;
        }
    };
    // SAFETY: thread timers (no window, no callback): WM_TIMER, with the returned id in wParam,
    // arrives in this loop.
    let (watchdog, _) = unsafe {
        (
            SetTimer(None, 0, WATCHDOG_MS, None),
            SetTimer(None, 0, TICK_MS, None),
        )
    };
    // Out of context: the callback runs in this loop, not inside the other process.
    // SAFETY: `on_win_event` lives as long as the process.
    let win_event =
        |e| unsafe { SetWinEventHook(e, e, None, Some(on_win_event), 0, 0, WINEVENT_OUTOFCONTEXT) };
    let fg = win_event(EVENT_SYSTEM_FOREGROUND);
    let desk = win_event(EVENT_SYSTEM_DESKTOPSWITCH);
    let sink = mouse_sink();
    // SAFETY: plain getter.
    if ready.send(Ok(unsafe { GetCurrentThreadId() })).is_err() {
        // SAFETY: the hook installed above.
        let _ = unsafe { UnhookWindowsHookEx(hook) };
        return;
    }
    let mut seen = last_input();
    KB_TIME.store(seen, Relaxed);
    let mut mouse = seen;
    // SAFETY: standard message loop on this thread; 0 is WM_QUIT, -1 an error.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        if msg.message == WM_INPUT {
            // SAFETY: plain getter for the message just retrieved.
            mouse = unsafe { GetMessageTime() } as u32;
            if mouse_down(msg.lParam) {
                dispatch(Input::Mouse);
            }
        } else if msg.message == WM_TIMER && msg.wParam.0 != watchdog {
            dispatch(Input::Tick);
        } else if msg.message == WM_TIMER {
            let now = last_input();
            let missed = |t: u32| now.wrapping_sub(t) as i32 > SLACK_MS as i32;
            if now != seen && missed(KB_TIME.load(Relaxed)) && missed(mouse) && expected() {
                // Input came that neither the hook nor Raw Input saw: Windows removed the hook.
                // SAFETY: the current hook handle; a removed hook just fails to unhook.
                let _ = unsafe { UnhookWindowsHookEx(hook) };
                match install() {
                    Ok(h) => {
                        hook = h;
                        eprintln!("tabswitcher: keyboard hook reinstalled (timed out)");
                        dispatch(Input::Resync(false));
                    }
                    Err(e) => eprintln!("tabswitcher: cannot reinstall the keyboard hook: {e}"),
                }
            }
            seen = now;
        }
        // SAFETY: a message from GetMessage.
        unsafe { DispatchMessageW(&msg) };
    }
    // SAFETY: the hooks and the window created above.
    unsafe {
        let _ = UnhookWindowsHookEx(hook);
        let _ = UnhookWinEvent(fg);
        let _ = UnhookWinEvent(desk);
        if let Some(w) = sink {
            let _ = DestroyWindow(w);
        }
    }
    HANDLER.with(|h| h.borrow_mut().take());
}

/// Hands `input` to the handler. A panic must not unwind into Windows, and a handler that is
/// already running (re-entered through a message pump) lets the input through.
pub(crate) fn dispatch(input: Input) -> bool {
    HANDLER.with(|h| {
        let Ok(mut h) = h.try_borrow_mut() else {
            return false;
        };
        let Some(f) = h.as_mut() else {
            return false;
        };
        catch_unwind(AssertUnwindSafe(|| f(input))).unwrap_or(false)
    })
}

unsafe extern "system" fn proc(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, lparam points to the event's KBDLLHOOKSTRUCT.
        let kb = unsafe { *(l.0 as *const KBDLLHOOKSTRUCT) };
        KB_TIME.store(kb.time, Relaxed);
        let down = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        if dispatch(Input::Key(kb, down)) {
            return LRESULT(1);
        }
    }
    // SAFETY: passing the event on unchanged.
    unsafe { CallNextHookEx(None, code, w, l) }
}

/// A message-only window receiving every mouse event as WM_INPUT, even in the background.
/// Cheaper than a low-level mouse hook, which would sit in the path of every mouse move.
fn mouse_sink() -> Option<HWND> {
    // SAFETY: a message-only STATIC window (its window procedure does the WM_INPUT cleanup)
    // registered for the generic mouse usage.
    unsafe {
        let w = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            windows::core::w!("STATIC"),
            None,
            WINDOW_STYLE::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )
        .ok()?;
        let dev = RAWINPUTDEVICE {
            usUsagePage: 0x01,
            usUsage: 0x02,
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: w,
        };
        if RegisterRawInputDevices(&[dev], size_of::<RAWINPUTDEVICE>() as u32).is_err() {
            let _ = DestroyWindow(w);
            return None;
        }
        Some(w)
    }
}

/// A WM_INPUT carrying a mouse button press.
fn mouse_down(l: LPARAM) -> bool {
    let mut ri = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    // SAFETY: the handle of this WM_INPUT; `ri` is a RAWINPUT of the size passed (a mouse
    // packet fits; a larger one fails and reads as no press).
    let n = unsafe {
        GetRawInputData(
            HRAWINPUT(l.0 as _),
            RID_INPUT,
            Some(&mut ri as *mut RAWINPUT as *mut _),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    // SAFETY: the mouse member is the one filled for RIM_TYPEMOUSE.
    n != u32::MAX
        && ri.header.dwType == RIM_TYPEMOUSE.0
        && unsafe { ri.data.mouse.Anonymous.Anonymous.usButtonFlags } & BUTTONS_DOWN != 0
}

/// The hook should be seeing the keyboard: not on the secure desktop (no focus window) and
/// not while an elevated window, which UIPI shields from our hook, is in front.
fn expected() -> bool {
    // SAFETY: plain getter.
    let fg = unsafe { GetForegroundWindow() };
    crate::layouts::focus_window().is_some() && !crate::focus::app(fg).elevated
}

unsafe extern "system" fn on_win_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    if event == EVENT_SYSTEM_DESKTOPSWITCH {
        dispatch(Input::Resync(true));
    } else if !hwnd.is_invalid() {
        dispatch(Input::Foreground(hwnd));
    }
}
