//! Hotkey strings from `Settings` and the double-Shift detector. Pure logic, no system calls.

use crate::settings::Settings;

pub const SHIFT: u8 = 1;
pub const CTRL: u8 = 2;
pub const OPT: u8 = 4;
pub const CMD: u8 = 8;
/// Max time a Shift tap is held, and max gap between the two taps.
const WINDOW_MS: u64 = 300;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hotkey {
    DoubleShift,
    /// `mods`: SHIFT | CTRL | OPT | CMD bits.
    Combo {
        mods: u8,
        keycode: u16,
    },
}

/// `"double:shift"` or `"<mods>+<keycode>"`, mods from cmd, ctrl, opt, shift (at least one).
/// Keycodes are macOS `kVK_*` on both platforms; on Windows `cmd` is Win and `opt` is Alt.
/// None for an empty (disabled) or invalid string.
pub fn parse(s: &str) -> Option<Hotkey> {
    if s == "double:shift" {
        return Some(Hotkey::DoubleShift);
    }
    let mut parts: Vec<&str> = s.split('+').collect();
    let keycode: u16 = parts.pop()?.parse().ok()?;
    let mut mods = 0;
    for p in parts {
        let m = match p {
            "shift" => SHIFT,
            "ctrl" => CTRL,
            "opt" => OPT,
            "cmd" => CMD,
            _ => return None,
        };
        if mods & m != 0 {
            return None;
        }
        mods |= m;
    }
    (mods != 0 && keycode < 128).then_some(Hotkey::Combo { mods, keycode })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    ConvertLast,
    ConvertSelection,
    Transliterate,
    ToggleCase,
    Pause,
}

const COMMANDS: [Command; 5] = [
    Command::ConvertLast,
    Command::ConvertSelection,
    Command::Transliterate,
    Command::ToggleCase,
    Command::Pause,
];

#[derive(Clone, Copy, Debug, Default)]
pub struct Hotkeys {
    keys: [Option<Hotkey>; 5],
    enabled: bool,
}

impl Hotkeys {
    pub fn from_settings(s: &Settings) -> Hotkeys {
        Hotkeys {
            keys: [
                &s.hotkey_convert_last,
                &s.hotkey_convert_selection,
                &s.hotkey_transliterate,
                &s.hotkey_toggle_case,
                &s.hotkey_pause,
            ]
            .map(|h| parse(h)),
            enabled: s.enabled,
        }
    }

    /// The first command bound to `h`; while paused or under secure input (a password field
    /// has focus) only Pause works.
    fn find(&self, h: Hotkey, secure: bool) -> Option<Command> {
        COMMANDS
            .into_iter()
            .zip(self.keys)
            .find(|&(c, k)| k == Some(h) && (self.enabled && !secure || c == Command::Pause))
            .map(|(c, _)| c)
    }

    pub fn combo(&self, mods: u8, keycode: u16, secure: bool) -> Option<Command> {
        self.find(Hotkey::Combo { mods, keycode }, secure)
    }

    pub fn double_shift(&self, secure: bool) -> Option<Command> {
        self.find(Hotkey::DoubleShift, secure)
    }
}

/// Two Shift taps: each held at most WINDOW_MS, the second pressed at most WINDOW_MS after the
/// first is released, nothing else pressed in between.
#[derive(Debug, Default)]
pub struct DoubleShift {
    down_at: Option<u64>,
    /// Release time of a completed first tap.
    tap_end: Option<u64>,
}

impl DoubleShift {
    /// Shift alone went down or up at `t_ms`. True when this release completes a double tap.
    pub fn shift(&mut self, down: bool, t_ms: u64) -> bool {
        if down {
            if self.down_at.is_some() {
                // The other Shift while one is held.
                self.interrupt();
            } else {
                self.tap_end = self
                    .tap_end
                    .filter(|&e| t_ms.saturating_sub(e) <= WINDOW_MS);
                self.down_at = Some(t_ms);
            }
            return false;
        }
        let Some(d) = self.down_at.take() else {
            return false;
        };
        if t_ms.saturating_sub(d) > WINDOW_MS {
            self.tap_end = None;
            false
        } else if self.tap_end.take().is_some() {
            true
        } else {
            self.tap_end = Some(t_ms);
            false
        }
    }

    /// Any other key or modifier.
    pub fn interrupt(&mut self) {
        *self = DoubleShift::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The macOS defaults; Windows has its own (`Settings::default`).
    fn mac() -> Settings {
        Settings {
            hotkey_convert_selection: "opt+shift+49".into(),
            hotkey_transliterate: "ctrl+opt+17".into(),
            hotkey_toggle_case: "ctrl+opt+8".into(),
            hotkey_pause: "ctrl+opt+35".into(),
            ..Settings::default()
        }
    }

    #[test]
    fn parses_defaults_and_rejects_junk() {
        let d = Settings::default();
        for h in [
            &d.hotkey_convert_last,
            &d.hotkey_convert_selection,
            &d.hotkey_transliterate,
            &d.hotkey_toggle_case,
            &d.hotkey_pause,
        ] {
            assert!(parse(h).is_some(), "{h}");
        }
        let s = mac();
        assert_eq!(parse(&s.hotkey_convert_last), Some(Hotkey::DoubleShift));
        assert_eq!(
            parse(&s.hotkey_convert_selection),
            Some(Hotkey::Combo {
                mods: OPT | SHIFT,
                keycode: 49
            })
        );
        assert_eq!(
            parse("cmd+ctrl+opt+shift+0"),
            Some(Hotkey::Combo {
                mods: 15,
                keycode: 0
            })
        );
        for bad in [
            "",
            "49",
            "opt",
            "opt+",
            "opt+x",
            "alt+1",
            "opt+opt+1",
            "opt+200",
            "double:ctrl",
            "OPT+1",
            " opt+1",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn matching_and_pause_only_while_disabled() {
        let mut s = mac();
        let h = Hotkeys::from_settings(&s);
        assert_eq!(h.double_shift(false), Some(Command::ConvertLast));
        assert_eq!(
            h.combo(OPT | SHIFT, 49, false),
            Some(Command::ConvertSelection)
        );
        assert_eq!(h.combo(CTRL | OPT, 17, false), Some(Command::Transliterate));
        assert_eq!(h.combo(CTRL | OPT, 8, false), Some(Command::ToggleCase));
        assert_eq!(h.combo(CTRL | OPT, 35, false), Some(Command::Pause));
        assert_eq!(h.combo(OPT, 49, false), None);
        assert_eq!(h.combo(OPT | SHIFT | CMD, 49, false), None);
        // Secure input: only Pause.
        assert_eq!(h.double_shift(true), None);
        assert_eq!(h.combo(OPT | SHIFT, 49, true), None);
        assert_eq!(h.combo(CTRL | OPT, 35, true), Some(Command::Pause));
        s.enabled = false;
        let h = Hotkeys::from_settings(&s);
        assert_eq!(h.double_shift(false), None);
        assert_eq!(h.combo(OPT | SHIFT, 49, false), None);
        assert_eq!(h.combo(CTRL | OPT, 35, false), Some(Command::Pause));
        s.hotkey_convert_last = String::new();
        s.enabled = true;
        assert_eq!(Hotkeys::from_settings(&s).double_shift(false), None);
    }

    /// Feeds (down, t) pairs; returns the times at which a double tap fired.
    fn run(ev: &[(bool, u64)]) -> Vec<u64> {
        let mut d = DoubleShift::default();
        ev.iter()
            .filter(|&&(down, t)| d.shift(down, t))
            .map(|&(_, t)| t)
            .collect()
    }

    #[test]
    fn double_shift() {
        assert_eq!(
            run(&[(true, 0), (false, 80), (true, 200), (false, 260)]),
            [260]
        );
        // Gap too long.
        assert!(run(&[(true, 0), (false, 80), (true, 400), (false, 450)]).is_empty());
        // First tap held too long (Shift used as a modifier).
        assert!(run(&[(true, 0), (false, 500), (true, 550), (false, 600)]).is_empty());
        // Second tap held too long.
        assert!(run(&[(true, 0), (false, 80), (true, 100), (false, 500)]).is_empty());
        // A slow pair then a quick tap: the slow second tap starts a new pair.
        assert_eq!(
            run(&[
                (true, 0),
                (false, 80),
                (true, 400),
                (false, 450),
                (true, 500),
                (false, 550)
            ]),
            [550]
        );
        // Triple tap fires once; a fourth tap fires again.
        assert_eq!(
            run(&[
                (true, 0),
                (false, 50),
                (true, 100),
                (false, 150),
                (true, 200),
                (false, 250),
                (true, 300),
                (false, 350)
            ]),
            [150, 350]
        );
    }

    #[test]
    fn double_shift_interrupted() {
        let mut d = DoubleShift::default();
        assert!(!d.shift(true, 0) && !d.shift(false, 50));
        d.interrupt(); // a key between the taps
        assert!(!d.shift(true, 100) && !d.shift(false, 150));
        // Both Shifts: left down, right down.
        let mut d = DoubleShift::default();
        assert!(!d.shift(true, 0) && !d.shift(false, 50));
        assert!(!d.shift(true, 100) && !d.shift(true, 120));
        assert!(!d.shift(false, 150));
    }
}
