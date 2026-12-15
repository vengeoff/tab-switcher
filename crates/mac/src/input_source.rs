//! Keyboard input sources (Carbon TIS): the enabled layouts of the active languages, the current one,
//! switching, and the `KeyMap` built from their key layout data.

use core_foundation::array::{CFArray, CFArrayRef};
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::data::{CFDataGetBytePtr, CFDataRef};
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::string::{CFString, CFStringRef};
use std::ffi::c_void;
use tabswitcher_core::detect::{PairMode, pair_mode};
use tabswitcher_core::layout::{KeyMap, Lang, Row};
use tabswitcher_core::settings::{MAX_LANGUAGES, Settings};

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn TISCreateInputSourceList(props: CFDictionaryRef, include_all_installed: u8) -> CFArrayRef;
    fn TISCopyCurrentKeyboardInputSource() -> CFTypeRef;
    fn TISGetInputSourceProperty(src: CFTypeRef, key: CFStringRef) -> CFTypeRef;
    fn TISSelectInputSource(src: CFTypeRef) -> i32;
    fn LMGetKbdType() -> u8;
    #[allow(clippy::too_many_arguments)]
    fn UCKeyTranslate(
        layout: *const c_void,
        keycode: u16,
        action: u16,
        modifiers: u32,
        kbd_type: u32,
        options: u32,
        dead_key_state: *mut u32,
        max_len: usize,
        len: *mut usize,
        out: *mut u16,
    ) -> i32;
    static kTISPropertyInputSourceID: CFStringRef;
    static kTISPropertyInputSourceType: CFStringRef;
    static kTISPropertyInputSourceLanguages: CFStringRef;
    static kTISPropertyLocalizedName: CFStringRef;
    static kTISPropertyUnicodeKeyLayoutData: CFStringRef;
    static kTISTypeKeyboardLayout: CFStringRef;
    pub static kTISNotifySelectedKeyboardInputSourceChanged: CFStringRef;
}

unsafe extern "C" {
    static _dispatch_main_q: u8;
    fn dispatch_async_f(queue: *const u8, ctx: *mut c_void, f: extern "C" fn(*mut c_void));
}

/// Runs `f(ctx)` on the main queue. All TIS calls go there except at start: HIToolbox aborts
/// the process when TIS is used from two threads at once (seen on macOS 26).
pub fn main_async(ctx: *mut c_void, f: extern "C" fn(*mut c_void)) {
    // SAFETY: the main queue lives for the process; `f` owns `ctx`.
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, ctx, f) };
}

const UC_KEY_ACTION_DOWN: u16 = 0;
/// `shiftKey >> 8`, the modifier format UCKeyTranslate takes.
const UC_SHIFT: u32 = 0x0200 >> 8;
/// `optionKey >> 8`.
const UC_OPT: u32 = 0x0800 >> 8;
const UC_NO_DEAD_KEYS: u32 = 1 << 0;
/// Return, Tab, Space: the engine handles them without the key map.
const SKIP: [u16; 3] = [36, 48, 49];

pub struct Source {
    src: CFType,
    pub id: String,
}

/// One layout per supported language, chosen once at start: the active set.
pub struct Sources(Vec<(Lang, Source)>);

// SAFETY: TIS input sources are immutable CF objects; CF retain/release is thread-safe.
unsafe impl Send for Sources {}
// SAFETY: see Send; no method mutates the sources.
unsafe impl Sync for Sources {}

fn prop(src: &CFType, key: CFStringRef) -> Option<CFType> {
    // SAFETY: `src` is a live TIS input source; the result follows the Get rule, so it is retained here.
    let p = unsafe { TISGetInputSourceProperty(src.as_CFTypeRef(), key) };
    // SAFETY: non-null CF object owned by the source.
    (!p.is_null()).then(|| unsafe { CFType::wrap_under_get_rule(p) })
}

fn id_of(src: &CFType) -> String {
    // SAFETY: reading a framework constant.
    let key = unsafe { kTISPropertyInputSourceID };
    prop(src, key)
        .and_then(|v| v.downcast::<CFString>())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

fn languages(src: &CFType) -> Vec<String> {
    // SAFETY: reading a framework constant.
    let key = unsafe { kTISPropertyInputSourceLanguages };
    let Some(v) = prop(src, key) else {
        return Vec::new();
    };
    if !v.instance_of::<CFArray<CFType>>() {
        return Vec::new();
    }
    // SAFETY: type checked above; wrap retains.
    let arr: CFArray<CFType> = unsafe { CFArray::wrap_under_get_rule(v.as_CFTypeRef() as _) };
    arr.iter()
        .filter_map(|s| s.downcast::<CFString>().map(|s| s.to_string()))
        .collect()
}

fn current_source() -> Option<CFType> {
    // SAFETY: returns a +1 reference or null.
    let p = unsafe { TISCopyCurrentKeyboardInputSource() };
    // SAFETY: non-null, owned (Create rule).
    (!p.is_null()).then(|| unsafe { CFType::wrap_under_create_rule(p) })
}

/// Keyboard layouts (not input methods): the enabled ones, or with `all` every installed one.
fn layouts(all: bool) -> Vec<CFType> {
    // SAFETY: reading framework constants.
    let (k, v) = unsafe { (kTISPropertyInputSourceType, kTISTypeKeyboardLayout) };
    // SAFETY: constants are valid CFStrings for the process lifetime.
    let filter = unsafe {
        CFDictionary::from_CFType_pairs(&[(
            CFString::wrap_under_get_rule(k),
            CFString::wrap_under_get_rule(v),
        )])
    };
    // SAFETY: valid dictionary; returns a +1 array or null.
    let list = unsafe { TISCreateInputSourceList(filter.as_concrete_TypeRef(), all as u8) };
    if list.is_null() {
        return Vec::new();
    }
    // SAFETY: non-null, owned (Create rule).
    let list: CFArray<CFType> = unsafe { CFArray::wrap_under_create_rule(list) };
    list.iter().map(|s| s.clone()).collect()
}

/// Enabled keyboard layouts of a supported language (the first of a layout's languages
/// decides): (TIS id, localized name, language, source).
fn enabled() -> Vec<(String, String, Lang, CFType)> {
    // SAFETY: reading a framework constant.
    let name_key = unsafe { kTISPropertyLocalizedName };
    layouts(false)
        .into_iter()
        .filter_map(|s| {
            let lang = languages(&s).first().and_then(|c| Lang::from_code(c))?;
            let name = prop(&s, name_key)
                .and_then(|v| v.downcast::<CFString>())
                .map(|n| n.to_string())
                .unwrap_or_default();
            Some((id_of(&s), name, lang, s))
        })
        .collect()
}

/// (TIS id, localized name, language) of every enabled layout of a supported language.
pub fn enabled_layouts() -> Vec<(String, String, Lang)> {
    enabled()
        .into_iter()
        .map(|(id, n, l, _)| (id, n, l))
        .collect()
}

/// Languages chosen automatically: from the current layout's language (else each installed one
/// in turn), every installed language that is an Auto pair with all chosen so far. A
/// `ManualOnly` partner (UK next to RU) would cut recall of the pairs around it: it is only
/// added by hand. None if no two installed languages are an Auto pair.
fn auto_choice(cur: Option<Lang>, installed: &[Lang]) -> Option<Vec<Lang>> {
    cur.iter()
        .chain(installed)
        .map(|&start| {
            let mut set = vec![start];
            for &l in installed {
                if set.len() < MAX_LANGUAGES
                    && set.iter().all(|&m| pair_mode(l, m) == PairMode::Auto)
                {
                    set.push(l);
                }
            }
            set.sort();
            set
        })
        .find(|s| s.len() >= 2)
}

impl Sources {
    /// Per language: the layout chosen in `settings.layouts`, else the current layout, else a
    /// preferred one (ABC/US for EN), else the first enabled one. Languages: `settings.languages`,
    /// else `auto_choice` (typically EN+RU). A chosen layout or
    /// language that is no longer enabled is a warning, not an error; fewer than two chosen
    /// languages left falls back to auto. Needs two languages.
    pub fn find(settings: &Settings) -> Result<(Sources, Vec<String>), String> {
        let layouts = enabled();
        let cur = current_source().map(|s| id_of(&s)).unwrap_or_default();
        let preferred = |lang| match lang {
            Lang::En => &["com.apple.keylayout.ABC", "com.apple.keylayout.US"][..],
            Lang::Ru => &["com.apple.keylayout.Russian"][..],
            Lang::De => &["com.apple.keylayout.German"][..],
            Lang::Pl => &[
                "com.apple.keylayout.PolishPro",
                "com.apple.keylayout.Polish",
            ][..],
            _ => &[][..],
        };
        let mut warnings = Vec::new();
        for (l, id) in &settings.layouts {
            if !layouts.iter().any(|x| x.0 == *id && x.2 == *l) {
                warnings.push(format!(
                    "{}: keyboard layout {id} is not enabled, another one is used",
                    l.code()
                ));
            }
        }
        let pick = |lang: Lang| {
            let cands: Vec<_> = layouts.iter().filter(|x| x.2 == lang).collect();
            let has = |id: &str| cands.iter().find(|x| x.0 == id);
            let best = settings
                .layouts
                .get(&lang)
                .and_then(|id| has(id))
                .or_else(|| has(&cur))
                .or_else(|| preferred(lang).iter().find_map(|p| has(p)))
                .or(cands.first());
            best.map(|x| Source {
                src: x.3.clone(),
                id: x.0.clone(),
            })
        };
        let collect = |langs: &[Lang]| -> Vec<(Lang, Source)> {
            let mut v: Vec<_> = langs.iter().filter_map(|&l| Some((l, pick(l)?))).collect();
            v.truncate(MAX_LANGUAGES);
            v
        };
        let mut found = collect(&settings.languages);
        for l in &settings.languages {
            if !found.iter().any(|f| f.0 == *l) {
                warnings.push(format!("{}: no keyboard layout enabled", l.code()));
            }
        }
        if found.len() < 2 {
            if !settings.languages.is_empty() {
                warnings
                    .push("fewer than two chosen languages have a layout: automatic choice".into());
            }
            let installed: Vec<Lang> = Lang::ALL
                .iter()
                .copied()
                .filter(|&l| pick(l).is_some())
                .collect();
            let cur_lang = layouts.iter().find(|x| x.0 == cur).map(|x| x.2);
            // No two layouts switch on their own: all of them for the hotkey.
            found = collect(&auto_choice(cur_lang, &installed).unwrap_or(installed));
        }
        if found.len() < 2 {
            return Err(
                "fewer than two supported languages have an enabled keyboard layout \
                 (System Settings > Keyboard > Input Sources)"
                    .into(),
            );
        }
        Ok((Sources(found), warnings))
    }

    pub fn get(&self, lang: Lang) -> Option<&Source> {
        self.0.iter().find(|s| s.0 == lang).map(|s| &s.1)
    }

    /// Language of the current input source; None if it is none of the chosen layouts.
    pub fn current(&self) -> Option<Lang> {
        let id = id_of(&current_source()?);
        self.0.iter().find(|s| s.1.id == id).map(|s| s.0)
    }

    pub fn keymap(&self) -> Result<KeyMap, String> {
        let rows = self
            .0
            .iter()
            .map(|(l, s)| Ok((*l, s.rows(false)?)))
            .collect::<Result<Vec<_>, String>>()?;
        let tables: Vec<(Lang, &[Row])> = rows.iter().map(|(l, r)| (*l, r.as_slice())).collect();
        let mut km = KeyMap::new(&tables);
        for (l, s) in &self.0 {
            // A layout without an Option level just has none.
            km.set_alt(*l, &s.rows(true).unwrap_or_default());
        }
        Ok(km)
    }
}

impl Source {
    /// An installed keyboard layout by TIS id, enabled or not (`examples/dump_layouts.rs`).
    pub fn installed(id: &str) -> Option<Source> {
        layouts(true)
            .into_iter()
            .find(|s| id_of(s) == id)
            .map(|src| Source {
                src,
                id: id.to_string(),
            })
    }

    /// `TISSelectInputSource`. Main thread only (TIS expects it); see `Inner::switch_layout`.
    pub fn select(&self) {
        // SAFETY: a valid input source, kept alive by `self`.
        unsafe { TISSelectInputSource(self.src.as_CFTypeRef()) };
    }

    /// (keycode, unshifted, shifted) for keycodes 0..=50, dead keys ignored; with `opt` the
    /// Option level (Polish Pro letters).
    pub fn rows(&self, opt: bool) -> Result<Vec<(u16, char, char)>, String> {
        // SAFETY: reading a framework constant.
        let key = unsafe { kTISPropertyUnicodeKeyLayoutData };
        let data =
            prop(&self.src, key).ok_or_else(|| format!("{}: no key layout data", self.id))?;
        // SAFETY: the property is a CFData holding a UCKeyboardLayout; `data` keeps it alive.
        let layout = unsafe { CFDataGetBytePtr(data.as_CFTypeRef() as CFDataRef) } as *const c_void;
        // SAFETY: plain getter.
        let kbd = unsafe { LMGetKbdType() } as u32;
        let tr = |k: u16, mods: u32| {
            let (mut dead, mut len, mut out) = (0u32, 0usize, [0u16; 4]);
            // SAFETY: `layout` is valid while `data` lives; buffers are sized as passed.
            let st = unsafe {
                UCKeyTranslate(
                    layout,
                    k,
                    UC_KEY_ACTION_DOWN,
                    mods,
                    kbd,
                    UC_NO_DEAD_KEYS,
                    &mut dead,
                    out.len(),
                    &mut len,
                    out.as_mut_ptr(),
                )
            };
            let mut it = char::decode_utf16(out[..len.min(out.len())].iter().copied());
            match (st, it.next(), it.next()) {
                (0, Some(Ok(c)), None) if !c.is_control() => Some(c),
                _ => None,
            }
        };
        let base = if opt { UC_OPT } else { 0 };
        let rows: Vec<_> = (0..=50)
            .filter(|k| !SKIP.contains(k))
            .filter_map(|k| Some((k, tr(k, base)?, tr(k, base | UC_SHIFT)?)))
            .collect();
        if rows.is_empty() {
            return Err(format!("{}: key layout maps no keys", self.id));
        }
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_choice_takes_auto_pairs_from_the_current_layout() {
        use Lang::*;
        let all = [En, Ru, Uk, Be, Kk, De, Pl];
        assert_eq!(auto_choice(Some(En), &all), Some(vec![En, Ru]));
        assert_eq!(auto_choice(None, &all), Some(vec![En, Ru]));
        assert_eq!(auto_choice(Some(Uk), &[En, Ru, Uk]), Some(vec![En, Uk]));
        assert_eq!(auto_choice(Some(De), &[En, Ru, De, Pl]), Some(vec![Ru, De]));
        assert_eq!(auto_choice(Some(Kk), &[En, Ru, Kk]), Some(vec![En, Ru]));
        assert_eq!(auto_choice(Some(En), &[En, Kk]), None);
    }

    /// Live system: needs ABC/US and Russian/RussianWin enabled. Compares with the core fixtures.
    #[test]
    #[ignore]
    fn keymap_from_system() {
        let (s, _) = Sources::find(&Settings::default()).unwrap();
        for l in [Lang::En, Lang::Ru] {
            let src = s.get(l).unwrap();
            let rows = src.rows(false).unwrap();
            let line: Vec<String> = rows.iter().map(|(k, a, b)| format!("{k}={a}{b}")).collect();
            println!("{}: {}", src.id, line.join(" "));
        }
        println!("current: {:?}", s.current());
        let fixture = match s.get(Lang::Ru).unwrap().id.as_str() {
            "com.apple.keylayout.Russian" => KeyMap::us_russian(),
            "com.apple.keylayout.RussianWin" => KeyMap::us_russian_pc(),
            other => panic!("no fixture for {other}"),
        };
        let km = s.keymap().unwrap();
        for l in [Lang::En, Lang::Ru] {
            for k in 0..=50 {
                for shift in [false, true] {
                    assert_eq!(
                        km.char_for(l, k, shift),
                        fixture.char_for(l, k, shift),
                        "{l:?} {k} {shift}"
                    );
                }
            }
        }
    }
}
