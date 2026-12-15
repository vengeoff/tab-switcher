//! Password fields, the counterpart of macOS Secure Input: the classic Edit style (cheap, read
//! on focus changes in the hook) and UI Automation focus events on their own MTA thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationFocusChangedEventHandler,
    IUIAutomationFocusChangedEventHandler_Impl, UIA_IsPasswordPropertyId,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ES_PASSWORD, GWL_STYLE, GetClassNameW, GetWindowLongW,
};
use windows_core::{Ref, implement};

/// A classic Edit control (or RichEdit, WinForms TextBox) with the password style.
pub fn edit_password(hwnd: HWND) -> bool {
    let mut buf = [0u16; 64];
    // SAFETY: plain window queries, buffer sized as passed.
    let (n, style) = unsafe {
        (
            GetClassNameW(hwnd, &mut buf),
            GetWindowLongW(hwnd, GWL_STYLE),
        )
    };
    let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]).to_lowercase();
    class.contains("edit") && style & ES_PASSWORD != 0
}

#[implement(IUIAutomationFocusChangedEventHandler)]
struct Focus(Arc<AtomicBool>);

impl IUIAutomationFocusChangedEventHandler_Impl for Focus_Impl {
    fn HandleFocusChangedEvent(
        &self,
        sender: Ref<IUIAutomationElement>,
    ) -> windows_core::Result<()> {
        // SAFETY: a live element handed in by UIA, IsPassword cached with the event.
        let pw = sender.ok().is_ok_and(|e| unsafe {
            e.CachedIsPassword()
                .or_else(|_| e.CurrentIsPassword())
                .is_ok_and(|b| b.as_bool())
        });
        self.0.store(pw, Relaxed);
        Ok(())
    }
}

/// Keeps `password` equal to "the element with keyboard focus is a password field" (any app,
/// browsers included). Registering a UIA client turns on the accessibility tree in Chromium
/// browsers, which costs them memory and CPU: hence a setting.
pub struct Uia {
    stop: mpsc::Sender<()>,
    thread: JoinHandle<()>,
}

impl Uia {
    pub fn start(password: Arc<AtomicBool>) -> Option<Uia> {
        let (stop, rx) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("tabswitcher-uia".into())
            .spawn(move || {
                // SAFETY: COM on this thread, released below; handlers run on UIA's threads.
                unsafe {
                    if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                        return;
                    }
                    if let Ok(uia) = CoCreateInstance::<_, IUIAutomation>(
                        &CUIAutomation,
                        None,
                        CLSCTX_INPROC_SERVER,
                    ) {
                        let h: IUIAutomationFocusChangedEventHandler = Focus(password).into();
                        // IsPassword arrives with the event: no second cross-process call.
                        let cache = uia
                            .CreateCacheRequest()
                            .and_then(|c| c.AddProperty(UIA_IsPasswordPropertyId).map(|_| c))
                            .ok();
                        if uia.AddFocusChangedEventHandler(cache.as_ref(), &h).is_ok() {
                            let _ = rx.recv();
                            let _ = uia.RemoveAllEventHandlers();
                        }
                    }
                    CoUninitialize();
                }
            })
            .ok()?;
        Some(Uia { stop, thread })
    }

    pub fn stop(self) {
        let _ = self.stop.send(());
        let _ = self.thread.join();
    }
}
