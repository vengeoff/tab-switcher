//! The `WH_KEYBOARD_LL` hook on its own thread with a message loop, and its watchdog.

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{
    GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_ABOVE_NORMAL,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HC_ACTION, HHOOK, KBDLLHOOKSTRUCT, MSG,
    PM_NOREMOVE, PeekMessageW, PostThreadMessageW, SetTimer, SetWindowsHookExW,
    UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_QUIT, WM_SYSKEYDOWN, WM_TIMER,
};

/// Windows silently removes a hook that overran `LowLevelHooksTimeout`; checked this often.
const WATCHDOG_MS: u32 = 5000;

pub enum Input {
    /// A key event; true = down.
    Key(KBDLLHOOKSTRUCT, bool),
}

/// Runs on the hook thread for every input; returns true to swallow a key event. Must be quick:
/// all keyboard input in the session waits for it.
pub type Handler = Box<dyn FnMut(Input) -> bool + Send>;

thread_local! {
    static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
}

/// The hook ran since the last watchdog check.
static CALLED: AtomicBool = AtomicBool::new(false);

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
    // SAFETY: a thread timer (no window, no callback): WM_TIMER arrives in this loop.
    unsafe { SetTimer(None, 0, WATCHDOG_MS, None) };
    // SAFETY: plain getter.
    if ready.send(Ok(unsafe { GetCurrentThreadId() })).is_err() {
        // SAFETY: the hook installed above.
        let _ = unsafe { UnhookWindowsHookEx(hook) };
        return;
    }
    let mut seen = last_input();
    // SAFETY: standard message loop on this thread; 0 is WM_QUIT, -1 an error.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        if msg.message == WM_TIMER {
            let now = last_input();
            if now != seen && !CALLED.swap(false, Relaxed) {
                // Input happened but the hook never ran: Windows removed it.
                // SAFETY: the current hook handle; a removed hook just fails to unhook.
                let _ = unsafe { UnhookWindowsHookEx(hook) };
                match install() {
                    Ok(h) => {
                        hook = h;
                        eprintln!("tabswitcher: keyboard hook reinstalled (timed out)");
                    }
                    Err(e) => eprintln!("tabswitcher: cannot reinstall the keyboard hook: {e}"),
                }
            }
            seen = now;
        }
        // SAFETY: a message from GetMessage.
        unsafe { DispatchMessageW(&msg) };
    }
    // SAFETY: the hook installed above.
    let _ = unsafe { UnhookWindowsHookEx(hook) };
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
    CALLED.store(true, Relaxed);
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION, lparam points to the event's KBDLLHOOKSTRUCT.
        let kb = unsafe { *(l.0 as *const KBDLLHOOKSTRUCT) };
        let down = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        if dispatch(Input::Key(kb, down)) {
            return LRESULT(1);
        }
    }
    // SAFETY: passing the event on unchanged.
    unsafe { CallNextHookEx(None, code, w, l) }
}
