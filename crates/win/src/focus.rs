//! The foreground app: lowercase exe name (the AUMID for UWP apps) and whether it runs
//! elevated. Read on foreground changes only, never per key.

use std::ffi::c_void;
use std::sync::OnceLock;
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, HWND};
use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentProcessId, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId};
use windows::core::{PWSTR, w};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct App {
    /// `telegram.exe`; for UWP the AUMID (`Microsoft.WindowsCalculator_8wekyb3d8bbwe!App`).
    pub name: String,
    /// Runs above our integrity level: UIPI blocks our input there.
    pub elevated: bool,
    /// One of our own windows (settings, exception words): the engine stays out of it.
    pub own: bool,
}

/// An open process handle, closed on drop.
struct Process(HANDLE);

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: a handle we opened.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

impl Process {
    fn of(hwnd: HWND) -> Option<Process> {
        let mut pid = 0;
        // SAFETY: plain queries; a stale window gives pid 0, which OpenProcess refuses.
        unsafe {
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
        }
        .ok()
        .map(Process)
    }

    fn exe(&self) -> Option<String> {
        let mut buf = [0u16; 1024];
        let mut n = buf.len() as u32;
        // SAFETY: `n` is the buffer size in units; on success the path length.
        unsafe {
            QueryFullProcessImageNameW(self.0, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n)
        }
        .ok()?;
        let path = String::from_utf16_lossy(&buf[..n as usize]);
        Some(path.rsplit('\\').next()?.to_lowercase())
    }

    fn aumid(&self) -> Option<String> {
        let mut buf = [0u16; 256];
        let mut n = buf.len() as u32;
        // SAFETY: `n` is the buffer size in units; on success the length with the terminator.
        let r = unsafe { GetApplicationUserModelId(self.0, &mut n, Some(PWSTR(buf.as_mut_ptr()))) };
        (r == ERROR_SUCCESS).then(|| {
            String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1).min(buf.len())])
        })
    }

    /// A token we may not read belongs to a higher integrity level: counted as elevated.
    fn elevated(&self) -> bool {
        let mut tok = HANDLE::default();
        // SAFETY: a live process handle; `tok` receives a handle we close below.
        if unsafe { OpenProcessToken(self.0, TOKEN_QUERY, &mut tok) }.is_err() {
            return true;
        }
        let tok = Process(tok);
        let mut e = TOKEN_ELEVATION::default();
        let mut len = 0;
        // SAFETY: `e` is the TokenElevation struct of the size passed.
        let r = unsafe {
            GetTokenInformation(
                tok.0,
                TokenElevation,
                Some(&mut e as *mut TOKEN_ELEVATION as *mut c_void),
                size_of::<TOKEN_ELEVATION>() as u32,
                &mut len,
            )
        };
        r.is_ok() && e.TokenIsElevated != 0
    }
}

/// The app owning the top-level window `hwnd`. A process that cannot be opened counts as
/// elevated, with an empty name (fail closed).
pub fn app(hwnd: HWND) -> App {
    if hwnd.is_invalid() {
        return App::default();
    }
    let mut pid = 0;
    // SAFETY: plain queries.
    if unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid)) != 0 && pid == GetCurrentProcessId()
    } {
        return App {
            own: true,
            ..App::default()
        };
    }
    let Some(p) = Process::of(hwnd) else {
        return App {
            elevated: !ours_elevated(),
            ..App::default()
        };
    };
    let mut name = p.exe().unwrap_or_default();
    if name == "applicationframehost.exe" {
        // UWP: the frame belongs to a host process; the app's own process owns the CoreWindow.
        // SAFETY: a child-window lookup by class.
        let core =
            unsafe { FindWindowExW(Some(hwnd), None, w!("Windows.UI.Core.CoreWindow"), None) };
        if let Some(id) = core.ok().and_then(Process::of).and_then(|c| c.aumid()) {
            name = id;
        }
    }
    App {
        name,
        elevated: !ours_elevated() && p.elevated(),
        own: false,
    }
}

/// We run elevated ourselves: UIPI lets our input into elevated windows too.
fn ours_elevated() -> bool {
    static E: OnceLock<bool> = OnceLock::new();
    // SAFETY: the pseudo-handle of this process; closing it is a no-op.
    *E.get_or_init(|| Process(unsafe { GetCurrentProcess() }).elevated())
}
