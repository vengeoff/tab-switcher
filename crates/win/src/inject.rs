//! Synthetic input: the core plan as `SendInput` key strokes, and the replay queue that keeps
//! the user's keys behind a replacement. Pure except `send`.

pub use tabswitcher_core::inject::Step;
pub use tabswitcher_core::inject::plan;

/// `dwExtraInfo` of our replacement events: the hook passes them through untouched. "TABS".
pub const TAG: usize = 0x5441_4253;
/// `dwExtraInfo` of replayed user keys: the hook feeds them to the engine. "TABR".
pub const REPLAY: usize = 0x5441_4252;
/// One `INPUT` pair per UTF-16 unit.
pub const MAX_UNITS: usize = 1;
/// Held events before the hook gives up holding.
pub const QUEUE: usize = 64;
/// A hold longer than this (a replayed event swallowed by another hook, a stuck worker) ends.
pub const HOLD_MS: u64 = 500;

pub const KEYEVENTF_EXTENDEDKEY: u32 = 0x1;
pub const KEYEVENTF_KEYUP: u32 = 0x2;
pub const KEYEVENTF_UNICODE: u32 = 0x4;
const LLKHF_EXTENDED: u32 = 0x1;
const LLKHF_UP: u32 = 0x80;
/// Unassigned VK sent around a swallowed Alt/Win hotkey, so releasing Alt does not open the
/// menu bar and releasing Win the Start menu.
const VK_MASK: u16 = 0xE8;

/// One `KEYBDINPUT`: `flags` are `KEYEVENTF_*` bits.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stroke {
    pub vk: u16,
    pub scan: u16,
    pub flags: u32,
}

impl Stroke {
    /// The same key event as the hook saw it (`KBDLLHOOKSTRUCT` fields).
    pub fn from_hook(vk: u16, scan: u16, llkhf: u32) -> Stroke {
        let mut flags = 0;
        if llkhf & LLKHF_EXTENDED != 0 {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if llkhf & LLKHF_UP != 0 {
            flags |= KEYEVENTF_KEYUP;
        }
        Stroke { vk, scan, flags }
    }

    fn up(self) -> Stroke {
        Stroke {
            flags: self.flags | KEYEVENTF_KEYUP,
            ..self
        }
    }
}

/// Strokes for `steps`; `trigger` is the swallowed key-down `Step::Original` stands for.
pub fn strokes(steps: &[Step], trigger: Option<Stroke>) -> Vec<Stroke> {
    let mut out = Vec::new();
    for s in steps {
        match s {
            Step::Key(k) => {
                // The plan's keys: Backspace, Tab, Return (kVK) as (VK, scancode).
                let (vk, scan) = match k {
                    51 => (0x08, 0x0E),
                    48 => (0x09, 0x0F),
                    36 => (0x0D, 0x1C),
                    _ => continue,
                };
                let d = Stroke { vk, scan, flags: 0 };
                out.extend([d, d.up()]);
            }
            Step::Text(units) => {
                for &u in units {
                    let d = Stroke {
                        vk: 0,
                        scan: u,
                        flags: KEYEVENTF_UNICODE,
                    };
                    out.extend([d, d.up()]);
                }
            }
            Step::Original => out.extend(trigger),
        }
    }
    out
}

pub fn mask() -> [Stroke; 2] {
    let d = Stroke {
        vk: VK_MASK,
        ..Stroke::default()
    };
    [d, d.up()]
}

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Handle the event as usual. `replay`: the last replayed event came through with keys still
    /// held; ask the worker to send them (unless this event starts a new replacement).
    Process { replay: bool },
    /// Swallow it: it is queued and replayed after the replacement.
    Hold,
    /// The queue is full or held too long: pass it through untouched and reset the engine.
    /// `replay` as in `Process`.
    Bypass { replay: bool },
}

/// "Buffer and replay": while a replacement is in flight the hook holds the user's real key
/// events; the worker sends them back tagged `REPLAY` after it.
pub struct Replay {
    held: [Stroke; QUEUE],
    len: usize,
    /// A replacement is running.
    busy: bool,
    /// Replayed events the hook has not seen yet.
    sent: usize,
    /// When the current hold began (ms, caller's clock).
    since: u64,
}

impl Default for Replay {
    fn default() -> Replay {
        Replay {
            held: [Stroke::default(); QUEUE],
            len: 0,
            busy: false,
            sent: 0,
            since: 0,
        }
    }
}

impl Replay {
    /// The hook got `s`; `replayed`: it carries the `REPLAY` tag. No allocation.
    pub fn event(&mut self, s: Stroke, replayed: bool, now: u64) -> Verdict {
        if replayed {
            self.sent = self.sent.saturating_sub(1);
        }
        if !self.busy && self.sent == 0 && self.len == 0 {
            return Verdict::Process { replay: false };
        }
        let replay = !self.busy && self.sent == 0 && self.len > 0;
        if replayed && !self.busy {
            return Verdict::Process { replay };
        }
        if self.len == QUEUE || now.saturating_sub(self.since) > HOLD_MS {
            // Stop waiting for replayed events that will never come.
            self.sent = 0;
            return Verdict::Bypass {
                replay: !self.busy && self.len > 0,
            };
        }
        self.held[self.len] = s;
        self.len += 1;
        Verdict::Hold
    }

    /// The hook handed a replacement to the worker: hold everything until it is done.
    pub fn begin(&mut self, now: u64) {
        self.busy = true;
        self.since = now;
    }

    /// The worker finished the replacement: the held events, to send tagged `REPLAY`.
    pub fn take(&mut self, now: u64) -> Vec<Stroke> {
        let out = self.held[..self.len].to_vec();
        self.busy = false;
        self.sent += self.len;
        self.len = 0;
        self.since = now;
        out
    }
}

/// One `SendInput` call, every event tagged `tag`.
#[cfg(windows)]
pub fn send(strokes: &[Stroke], tag: usize) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, SendInput, VIRTUAL_KEY,
    };
    if strokes.is_empty() {
        return;
    }
    let inputs: Vec<INPUT> = strokes
        .iter()
        .map(|s| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VIRTUAL_KEY(s.vk),
                    wScan: s.scan,
                    dwFlags: KEYBD_EVENT_FLAGS(s.flags),
                    time: 0,
                    dwExtraInfo: tag,
                },
            },
        })
        .collect();
    // SAFETY: a valid INPUT array of the declared element size.
    unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use tabswitcher_core::layout::{KeyMap, Lang};

    fn d(vk: u16, scan: u16) -> Stroke {
        Stroke { vk, scan, flags: 0 }
    }

    fn text(s: &str) -> Vec<Stroke> {
        s.encode_utf16()
            .flat_map(|u| {
                let d = Stroke {
                    vk: 0,
                    scan: u,
                    flags: KEYEVENTF_UNICODE,
                };
                [d, d.up()]
            })
            .collect()
    }

    #[test]
    fn plan_to_strokes() {
        let km = KeyMap::us_russian_pc();
        // "ghbdtn" + Space -> 6 Backspaces, "привет", then the Space key-down itself.
        let space = Stroke::from_hook(0x20, 0x39, 0);
        let steps = plan(
            6,
            "привет",
            Some((49, false, false)),
            Lang::Ru,
            &km,
            MAX_UNITS,
        );
        let got = strokes(&steps, Some(space));
        let mut want: Vec<Stroke> = (0..6).flat_map(|_| [d(8, 0x0E), d(8, 0x0E).up()]).collect();
        want.extend(text("привет"));
        want.push(space);
        assert_eq!(got, want);
        // Tab and newline as keys; a surrogate pair as two unicode units.
        let got = strokes(&plan(0, "a\t😀\n", None, Lang::En, &km, 1), None);
        let mut want = text("a");
        want.extend([d(9, 0x0F), d(9, 0x0F).up()]);
        want.extend(text("😀"));
        want.extend([d(0x0D, 0x1C), d(0x0D, 0x1C).up()]);
        assert_eq!(got, want);
        // Hook flags: extended key-up.
        assert_eq!(
            Stroke::from_hook(0x25, 0x4B, 0x81).flags,
            KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP
        );
    }

    #[test]
    fn replay_keeps_order() {
        let mut r = Replay::default();
        let k = |i: u16| d(0x41 + i, 0x1E);
        assert_eq!(r.event(k(0), false, 0), Verdict::Process { replay: false });
        r.begin(0);
        for i in 1..4 {
            assert_eq!(r.event(k(i), false, 10), Verdict::Hold);
        }
        assert_eq!(r.take(20), [k(1), k(2), k(3)]);
        // A real key while the replay is on its way waits behind it.
        assert_eq!(r.event(k(1), true, 21), Verdict::Process { replay: false });
        assert_eq!(r.event(k(4), false, 22), Verdict::Hold);
        assert_eq!(r.event(k(2), true, 23), Verdict::Process { replay: false });
        // The last replayed event asks for the next batch.
        assert_eq!(r.event(k(3), true, 24), Verdict::Process { replay: true });
        assert_eq!(r.take(25), [k(4)]);
        assert_eq!(r.event(k(4), true, 26), Verdict::Process { replay: false });
        assert_eq!(r.event(k(5), false, 27), Verdict::Process { replay: false });
    }

    #[test]
    fn replayed_key_starting_a_replacement_holds_the_rest() {
        let mut r = Replay::default();
        let k = |i: u16| d(0x41 + i, 0x1E);
        r.begin(0);
        r.event(k(1), false, 1);
        r.event(k(2), false, 2);
        assert_eq!(r.take(3).len(), 2);
        assert_eq!(r.event(k(1), true, 4), Verdict::Process { replay: false });
        r.begin(4); // k(1) was a word boundary
        assert_eq!(r.event(k(2), true, 5), Verdict::Hold);
        assert_eq!(r.event(k(3), false, 6), Verdict::Hold);
        assert_eq!(r.take(7), [k(2), k(3)]);
    }

    #[test]
    fn overflow_and_stuck_hold_pass_through() {
        let mut r = Replay::default();
        r.begin(0);
        for i in 0..QUEUE {
            assert_eq!(r.event(d(i as u16, 0), false, 1), Verdict::Hold);
        }
        assert_eq!(
            r.event(d(0, 0), false, 1),
            Verdict::Bypass { replay: false }
        );
        assert_eq!(r.take(2).len(), QUEUE);
        // A replayed event that never comes back: the hold ends after HOLD_MS.
        for _ in 0..QUEUE - 1 {
            r.event(d(0, 0), true, 3);
        }
        assert_eq!(r.event(d(1, 0), false, 4), Verdict::Hold);
        // The hold started at take(2).
        assert_eq!(r.event(d(2, 0), false, 2 + HOLD_MS), Verdict::Hold);
        assert_eq!(
            r.event(d(3, 0), false, 3 + HOLD_MS),
            Verdict::Bypass { replay: true }
        );
        assert_eq!(r.take(5), [d(1, 0), d(2, 0)]);
        assert_eq!(
            r.event(d(1, 0), true, 6),
            Verdict::Process { replay: false }
        );
    }
}
