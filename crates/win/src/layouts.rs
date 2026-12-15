//! Installed keyboard layouts (HKL): the active set, the layout of the focused window, and the
//! `KeyMap` built with `ToUnicodeEx`.

use crate::keycodes;
use tabswitcher_core::layout::{KeyMap, Lang, Row};
use tabswitcher_core::settings::{Settings, auto_languages};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, GetKeyboardLayoutList, HKL, MAPVK_VSC_TO_VK_EX, MapVirtualKeyExW,
    ToUnicodeEx, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GUITHREADINFO, GetGUIThreadInfo, GetWindowThreadProcessId,
};

/// `ToUnicodeEx` flag: leave the keyboard state (dead keys) alone (Windows 10 1607+).
const NO_STATE_CHANGE: u32 = 0x4;
const US: u32 = 0x0409_0409;

/// One layout per supported language, chosen once at start: the active set.
pub struct Layouts(Vec<(Lang, HKL)>);

// SAFETY: an HKL is an identifier, not a pointer we dereference.
unsafe impl Send for Layouts {}
// SAFETY: see Send; nothing mutates the list.
unsafe impl Sync for Layouts {}

/// Low 32 bits as hex, the `Settings::layouts` format ("04190419").
pub fn hex(hkl: HKL) -> String {
    format!("{:08x}", id(hkl))
}

fn id(hkl: HKL) -> u32 {
    hkl.0 as usize as u32
}

/// `PRIMARYLANGID(LOWORD(hkl))`; IMEs (Japanese, Chinese, Korean) map to no language.
fn lang_of(hkl: HKL) -> Option<Lang> {
    match id(hkl) & 0x3ff {
        0x09 => Some(Lang::En),
        0x19 => Some(Lang::Ru),
        _ => None,
    }
}

/// Every layout in the user's language list.
pub fn installed() -> Vec<HKL> {
    // SAFETY: a count query, then a buffer of that size.
    let n = unsafe { GetKeyboardLayoutList(None) };
    let mut v = vec![HKL::default(); n.max(0) as usize];
    // SAFETY: as above.
    let n = unsafe { GetKeyboardLayoutList(Some(&mut v)) };
    v.truncate(n.max(0) as usize);
    v
}

/// The window with keyboard focus in the foreground thread, else its active window.
pub fn focus_window() -> Option<HWND> {
    let mut gti = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `gti` is sized as declared; thread 0 is the foreground thread.
    unsafe { GetGUIThreadInfo(0, &mut gti) }.ok()?;
    [gti.hwndFocus, gti.hwndActive]
        .into_iter()
        .find(|h| !h.is_invalid())
}

/// Layout of the thread owning `focus_window`. No cross-process call: cheap enough per key.
fn focus_layout() -> Option<HKL> {
    // SAFETY: plain queries on a window handle (a stale one gives thread 0, i.e. ours).
    let tid = unsafe { GetWindowThreadProcessId(focus_window()?, None) };
    Some(unsafe { GetKeyboardLayout(tid) })
}

/// (kVK, unshifted, shifted) for the character keys of `hkl`; dead keys give their own char.
pub fn rows(hkl: HKL) -> Vec<Row> {
    let tr = |vk: u32, scan: u16, state: &[u8; 256]| {
        let mut buf = [0u16; 4];
        // SAFETY: buffers sized as passed; NO_STATE_CHANGE keeps the dead-key state untouched.
        let n =
            unsafe { ToUnicodeEx(vk, scan.into(), state, &mut buf, NO_STATE_CHANGE, Some(hkl)) };
        match n {
            1 | -1 => char::from_u32(buf[0].into()).filter(|c| !c.is_control()),
            _ => None,
        }
    };
    let mut shift = [0u8; 256];
    shift[VK_SHIFT.0 as usize] = 0x80;
    keycodes::char_keys()
        .filter_map(|(scan, kvk)| {
            // SAFETY: plain translation query.
            let vk = unsafe { MapVirtualKeyExW(scan.into(), MAPVK_VSC_TO_VK_EX, Some(hkl)) };
            (vk != 0).then_some(())?;
            Some((kvk, tr(vk, scan, &[0; 256])?, tr(vk, scan, &shift)?))
        })
        .collect()
}

impl Layouts {
    /// Per language of `settings.languages` (empty: `auto_languages` of the installed ones): the
    /// layout chosen in `settings.layouts`, else the current one, else US for EN, else the first
    /// installed.
    /// Needs two languages.
    pub fn find(settings: &Settings) -> Result<Layouts, String> {
        let all = installed();
        let cur = focus_layout();
        let pick = |lang: Lang| {
            let cands: Vec<HKL> = all
                .iter()
                .copied()
                .filter(|&h| lang_of(h) == Some(lang))
                .collect();
            let chosen = settings.layouts.get(&lang);
            cands
                .iter()
                .find(|&&h| chosen == Some(&hex(h)))
                .or_else(|| cands.iter().find(|&&h| Some(h) == cur))
                .or_else(|| cands.iter().find(|&&h| id(h) == US))
                .or(cands.first())
                .copied()
        };
        let langs = if settings.languages.is_empty() {
            let installed: Vec<Lang> = Lang::ALL
                .iter()
                .copied()
                .filter(|&l| pick(l).is_some())
                .collect();
            // No two layouts switch on their own: all of them for the hotkey.
            auto_languages(cur.and_then(lang_of), &installed).unwrap_or(installed)
        } else {
            settings.languages.clone()
        };
        let found: Vec<(Lang, HKL)> = langs.iter().filter_map(|&l| Some((l, pick(l)?))).collect();
        if found.len() < 2 {
            let missing: Vec<&str> = langs
                .iter()
                .filter(|l| !found.iter().any(|f| f.0 == **l))
                .map(|l| l.code())
                .collect();
            return Err(format!(
                "no keyboard layout installed for {} (Settings > Time & language > \
                 Language & region)",
                missing.join(", ")
            ));
        }
        Ok(Layouts(found))
    }

    pub fn hkl(&self, lang: Lang) -> Option<HKL> {
        self.0.iter().find(|x| x.0 == lang).map(|x| x.1)
    }

    /// Language of the focused window's layout; None if it is none of the active set (an IME,
    /// a second layout of one language): the engine is then inactive.
    pub fn current(&self) -> Option<Lang> {
        let h = focus_layout()?;
        self.0.iter().find(|x| x.1 == h).map(|x| x.0)
    }

    // shortcut: two levels (none, Shift); AltGr waits for the core's third level (Task 36).
    pub fn keymap(&self) -> Result<KeyMap, String> {
        let rows: Vec<(Lang, Vec<Row>)> = self.0.iter().map(|&(l, h)| (l, rows(h))).collect();
        if let Some((l, _)) = rows.iter().find(|r| r.1.is_empty()) {
            return Err(format!("{}: keyboard layout maps no keys", l.code()));
        }
        let tables: Vec<(Lang, &[Row])> = rows.iter().map(|(l, r)| (*l, r.as_slice())).collect();
        Ok(KeyMap::new(&tables))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Live system: needs US and Russian enabled. Compares the letters with the core fixture.
    #[test]
    #[ignore]
    fn keymap_from_system() {
        let l = Layouts::find(&Settings::default()).unwrap();
        for (lang, h) in &l.0 {
            let line: Vec<String> = rows(*h)
                .iter()
                .map(|(k, a, b)| format!("{k}={a}{b}"))
                .collect();
            println!("{lang:?} {}: {}", hex(*h), line.join(" "));
        }
        println!("current: {:?}", l.current());
        let km = l.keymap().unwrap();
        let fixture = KeyMap::us_russian_pc();
        for lang in [Lang::En, Lang::Ru] {
            for k in 0..=50 {
                let want = fixture.char_for(lang, k, false);
                if want.is_some_and(char::is_alphabetic) {
                    assert_eq!(km.char_for(lang, k, false), want, "{lang:?} {k}");
                }
            }
        }
    }
}
