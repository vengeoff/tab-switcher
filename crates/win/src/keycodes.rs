//! PC scancodes to the macOS virtual key codes (`kVK_*`) the core speaks, modifier state built
//! from the hook's own events, and the Caps Lock rule. Pure, no system calls.

use tabswitcher_core::hotkey::{CMD, CTRL, OPT, SHIFT};
use tabswitcher_core::layout::{KeyMap, Lang};

/// (set-1 scancode, extended flag, kVK). Positions follow the ISO fixtures of the core: the key
/// left of `1` is kVK 10, the extra ISO key left of `Z` is 50. Pause, Scroll Lock and Print Screen
/// are F15, F14 and F13, as macOS maps them on PC keyboards.
const TABLE: &[(u16, bool, u16)] = &[
    (0x01, false, 53), // Esc
    (0x02, false, 18),
    (0x03, false, 19),
    (0x04, false, 20),
    (0x05, false, 21),
    (0x06, false, 23),
    (0x07, false, 22),
    (0x08, false, 26),
    (0x09, false, 28),
    (0x0A, false, 25),
    (0x0B, false, 29),
    (0x0C, false, 27), // -
    (0x0D, false, 24), // =
    (0x0E, false, 51), // Backspace
    (0x0F, false, 48), // Tab
    (0x10, false, 12), // Q
    (0x11, false, 13),
    (0x12, false, 14),
    (0x13, false, 15),
    (0x14, false, 17),
    (0x15, false, 16),
    (0x16, false, 32),
    (0x17, false, 34),
    (0x18, false, 31),
    (0x19, false, 35), // P
    (0x1A, false, 33), // [
    (0x1B, false, 30), // ]
    (0x1C, false, 36), // Enter
    (0x1C, true, 76),  // keypad Enter
    (0x1E, false, 0),  // A
    (0x1F, false, 1),
    (0x20, false, 2),
    (0x21, false, 3),
    (0x22, false, 5),
    (0x23, false, 4),
    (0x24, false, 38),
    (0x25, false, 40),
    (0x26, false, 37), // L
    (0x27, false, 41), // ;
    (0x28, false, 39), // '
    (0x29, false, 10), // `
    (0x2B, false, 42), // \
    (0x2C, false, 6),  // Z
    (0x2D, false, 7),
    (0x2E, false, 8),
    (0x2F, false, 9),
    (0x30, false, 11),
    (0x31, false, 45),
    (0x32, false, 46),  // M
    (0x33, false, 43),  // ,
    (0x34, false, 47),  // .
    (0x35, false, 44),  // /
    (0x35, true, 75),   // keypad /
    (0x37, false, 67),  // keypad *
    (0x37, true, 105),  // Print Screen
    (0x39, false, 49),  // Space
    (0x3B, false, 122), // F1
    (0x3C, false, 120),
    (0x3D, false, 99),
    (0x3E, false, 118),
    (0x3F, false, 96),
    (0x40, false, 97),
    (0x41, false, 98),
    (0x42, false, 100),
    (0x43, false, 101),
    (0x44, false, 109), // F10
    (0x57, false, 103), // F11
    (0x58, false, 111), // F12
    (0x45, false, 113), // Pause
    (0x45, true, 71),   // Num Lock
    (0x46, false, 107), // Scroll Lock
    (0x47, false, 89),  // keypad 7
    (0x48, false, 91),
    (0x49, false, 92),
    (0x4A, false, 78),
    (0x4B, false, 86),
    (0x4C, false, 87),
    (0x4D, false, 88),
    (0x4E, false, 69),
    (0x4F, false, 83),
    (0x50, false, 84),
    (0x51, false, 85),
    (0x52, false, 82),
    (0x53, false, 65), // keypad .
    (0x47, true, 115), // Home
    (0x48, true, 126), // Up
    (0x49, true, 116), // Page Up
    (0x4B, true, 123), // Left
    (0x4D, true, 124), // Right
    (0x4F, true, 119), // End
    (0x50, true, 125), // Down
    (0x51, true, 121), // Page Down
    (0x52, true, 114), // Insert (Help)
    (0x53, true, 117), // Delete
    (0x56, false, 50), // ISO key left of Z
    (0x5D, true, 110), // context menu
];

pub fn scan_to_kvk(scan: u16, extended: bool) -> Option<u16> {
    TABLE
        .iter()
        .find(|&&(s, e, _)| s == scan && e == extended)
        .map(|t| t.2)
}

/// (scancode, kVK) of the keys that type characters, Space, Tab and Return excluded: the rows
/// of a `KeyMap`.
pub fn char_keys() -> impl Iterator<Item = (u16, u16)> {
    TABLE
        .iter()
        .filter(|&&(_, e, k)| !e && k <= 50 && !matches!(k, 36 | 48 | 49))
        .map(|&(s, _, k)| (s, k))
}

pub const VK_LSHIFT: u16 = 0xA0;
pub const VK_RSHIFT: u16 = 0xA1;
const VK_LCONTROL: u16 = 0xA2;
const VK_RCONTROL: u16 = 0xA3;
const VK_LMENU: u16 = 0xA4;
const VK_RMENU: u16 = 0xA5;
const VK_LWIN: u16 = 0x5B;
const VK_RWIN: u16 = 0x5C;
const VK_CAPITAL: u16 = 0x14;

/// Navigation keys: with Num Lock off the keypad sends them without the extended flag.
pub fn is_nav(vk: u16) -> bool {
    // VK_CLEAR, VK_PRIOR..=VK_DOWN, VK_INSERT, VK_DELETE.
    matches!(vk, 0x0C | 0x21..=0x28 | 0x2D | 0x2E)
}

/// Modifier keys held, from the hook's key events (`GetAsyncKeyState` lags behind the hook).
#[derive(Clone, Copy, Debug, Default)]
pub struct Mods {
    /// One bit per modifier VK, `VK - 0xA0` for Shift/Ctrl/Alt, 6 and 7 for the Win keys.
    held: u8,
    /// Caps Lock is on.
    pub caps: bool,
    /// Caps Lock is held: its autorepeat does not toggle.
    caps_down: bool,
}

impl Mods {
    /// None if `vk` is no modifier; else whether the state changed (false on autorepeat).
    pub fn key(&mut self, vk: u16, down: bool) -> Option<bool> {
        let bit = match vk {
            VK_LSHIFT..=VK_RMENU => 1 << (vk - VK_LSHIFT),
            VK_LWIN => 1 << 6,
            VK_RWIN => 1 << 7,
            VK_CAPITAL => {
                let press = down && !self.caps_down;
                self.caps ^= press;
                self.caps_down = down;
                return Some(press);
            }
            _ => return None,
        };
        let was = self.held;
        if down {
            self.held |= bit;
        } else {
            self.held &= !bit;
        }
        Some(was != self.held)
    }

    /// Rebuilds the state from the system (`down(vk)`: the key is held; `caps`: the toggle, or
    /// keep the tracked one), after input the hook did not see: the secure desktop, elevated
    /// windows.
    pub fn sync(&mut self, down: impl Fn(u16) -> bool, caps: Option<bool>) {
        self.held = 0;
        for vk in [
            VK_LSHIFT,
            VK_RSHIFT,
            VK_LCONTROL,
            VK_RCONTROL,
            VK_LMENU,
            VK_RMENU,
            VK_LWIN,
            VK_RWIN,
        ] {
            if down(vk) {
                self.key(vk, true);
            }
        }
        if let Some(c) = caps {
            self.caps = c;
        }
        self.caps_down = down(VK_CAPITAL);
    }

    /// Modifier `vk` (Shift, Ctrl, Alt or Win, left or right) is held.
    pub fn has(&self, vk: u16) -> bool {
        let bit = match vk {
            VK_LWIN => 1 << 6,
            VK_RWIN => 1 << 7,
            _ => 1 << (vk - VK_LSHIFT),
        };
        self.held & bit != 0
    }

    /// `hotkey` bits. AltGr (Right Alt, which Windows sends with a Left Ctrl) is OPT alone.
    pub fn bits(&self) -> u8 {
        let altgr = self.has(VK_RMENU) && self.has(VK_LCONTROL);
        let ctrl = self.has(VK_RCONTROL) || self.has(VK_LCONTROL) && !altgr;
        [
            (self.has(VK_LSHIFT) || self.has(VK_RSHIFT), SHIFT),
            (ctrl, CTRL),
            (self.has(VK_LMENU) || self.has(VK_RMENU), OPT),
            (self.has(VK_LWIN) || self.has(VK_RWIN), CMD),
        ]
        .into_iter()
        .filter(|f| f.0)
        .fold(0, |m, f| m | f.1)
    }
}

/// Shift as Windows applies it to `keycode` in `layout`: Caps Lock + Shift types lowercase, so
/// Caps folds into Shift for letter keys.
pub fn shift_for(km: &KeyMap, layout: Lang, keycode: u16, shift: bool, caps: bool) -> bool {
    shift
        ^ (caps
            && km
                .char_for(layout, keycode, false)
                .is_some_and(char::is_alphabetic))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_folds_into_shift_for_letters_of_the_layout() {
        let km = KeyMap::us_russian_pc();
        // kVK 41: `;` in En, `ж` in Ru.
        assert!(!shift_for(&km, Lang::En, 41, false, true));
        assert!(shift_for(&km, Lang::Ru, 41, false, true));
        assert!(!shift_for(&km, Lang::Ru, 41, true, true));
        assert!(shift_for(&km, Lang::En, 41, true, true));
    }

    #[test]
    fn letter_block_matches_core_fixture() {
        let km = KeyMap::us_russian();
        let rows: [(u16, &str); 4] = [
            (0x02, "1234567890-="),
            (0x10, "qwertyuiop[]"),
            (0x1E, "asdfghjkl;'"),
            (0x2C, "zxcvbnm,./"),
        ];
        for (first, chars) in rows {
            for (i, c) in chars.chars().enumerate() {
                let k = scan_to_kvk(first + i as u16, false).unwrap();
                assert_eq!(km.char_for(Lang::En, k, false), Some(c), "{c}");
            }
        }
        // RU ё on the key left of 1, as in the RussianWin fixture.
        let pc = KeyMap::us_russian_pc();
        assert_eq!(
            pc.char_for(Lang::Ru, scan_to_kvk(0x29, false).unwrap(), false),
            Some('ё')
        );
        assert_eq!(scan_to_kvk(0x2B, false), Some(42));
        assert_eq!(char_keys().count(), 48);
    }

    #[test]
    fn reset_and_boundary_keys() {
        // Esc, arrows, Home, End, PageUp, PageDown, Delete: the engine's RESET_KEYS.
        let reset: Vec<u16> = [
            (0x01, false),
            (0x4B, true),
            (0x4D, true),
            (0x50, true),
            (0x48, true),
            (0x47, true),
            (0x4F, true),
            (0x49, true),
            (0x51, true),
            (0x53, true),
        ]
        .iter()
        .map(|&(s, e)| scan_to_kvk(s, e).unwrap())
        .collect();
        assert_eq!(reset, [53, 123, 124, 125, 126, 115, 119, 116, 121, 117]);
        // Space, Tab, Return, keypad Enter, Backspace.
        for (s, e, k) in [
            (0x39, false, 49),
            (0x0F, false, 48),
            (0x1C, false, 36),
            (0x1C, true, 76),
            (0x0E, false, 51),
        ] {
            assert_eq!(scan_to_kvk(s, e), Some(k));
        }
        // Keypad 7 with Num Lock on vs. Home; unknown keys.
        assert_eq!(scan_to_kvk(0x47, false), Some(89));
        assert!(is_nav(0x24));
        assert_eq!(scan_to_kvk(0x1E, true), None);
        assert_eq!(scan_to_kvk(0x7F, false), None);
        // One entry per (scancode, extended).
        for (i, a) in TABLE.iter().enumerate() {
            assert!(
                !TABLE[..i].iter().any(|b| (a.0, a.1) == (b.0, b.1)),
                "{a:?}"
            );
        }
    }

    #[test]
    fn mods_from_events() {
        let mut m = Mods::default();
        assert_eq!(m.key(0x41, true), None);
        assert_eq!(m.key(VK_LSHIFT, true), Some(true));
        assert_eq!(m.key(VK_LSHIFT, true), Some(false)); // autorepeat
        assert_eq!(m.bits(), SHIFT);
        // AltGr: Left Ctrl + Right Alt is OPT, not CTRL.
        m.key(VK_LCONTROL, true);
        assert_eq!(m.bits(), SHIFT | CTRL);
        m.key(VK_RMENU, true);
        assert_eq!(m.bits(), SHIFT | OPT);
        m.key(VK_RCONTROL, true);
        assert_eq!(m.bits(), SHIFT | CTRL | OPT);
        for vk in [VK_LSHIFT, VK_LCONTROL, VK_RMENU, VK_RCONTROL] {
            m.key(vk, false);
        }
        m.key(VK_LWIN, true);
        assert_eq!(m.bits(), CMD);
        assert!(!m.caps);
        m.key(VK_CAPITAL, true);
        m.key(VK_CAPITAL, true); // autorepeat does not toggle
        m.key(VK_CAPITAL, false);
        assert!(m.caps);
        // Win+L: Win-up went to the lock screen; Caps was toggled there.
        m.sync(|vk| vk == VK_RSHIFT, Some(false));
        assert_eq!(m.bits(), SHIFT);
        assert!(!m.caps);
        // A foreground change keeps the tracked toggle.
        m.caps = true;
        m.sync(|_| false, None);
        assert_eq!(m.bits(), 0);
        assert!(m.caps);
    }
}
