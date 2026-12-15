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
/// Backstop: a replacement that never reports back (a stuck `SendInput`) releases the hold.
pub const BUSY_MS: u64 = 2000;

pub const KEYEVENTF_EXTENDEDKEY: u32 = 0x1;
pub const KEYEVENTF_KEYUP: u32 = 0x2;
pub const KEYEVENTF_UNICODE: u32 = 0x4;
pub const KEYEVENTF_SCANCODE: u32 = 0x8;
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

/// Modifier keys as (VK, scan code, extended): Shift, Ctrl, Alt, Win, left then right. The
/// right-hand ones need the extended flag, or Windows takes them for the left-hand keys.
const MODIFIERS: [(u16, u16, bool); 8] = [
    (0xA0, 0x2A, false),
    (0xA1, 0x36, false),
    (0xA2, 0x1D, false),
    (0xA3, 0x1D, true),
    (0xA4, 0x38, false),
    (0xA5, 0x38, true),
    (0x5B, 0x5B, true),
    (0x5C, 0x5C, true),
];

/// Key-ups for the modifiers `down(vk)` reports held, and the key-downs that put them back.
/// Windows adds held modifiers to `SendInput`: under Ctrl or Alt a Backspace deletes a word or
/// undoes. A mask key on both sides keeps the releases from opening the menu bar or Start, or
/// switching the input language (Alt+Shift, Ctrl+Shift).
pub fn release(down: impl Fn(u16) -> bool) -> (Vec<Stroke>, Vec<Stroke>) {
    let held: Vec<Stroke> = MODIFIERS
        .iter()
        .filter(|m| down(m.0))
        .map(|&(vk, scan, ext)| Stroke {
            vk,
            scan,
            flags: if ext { KEYEVENTF_EXTENDEDKEY } else { 0 },
        })
        .collect();
    if held.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut up = mask().to_vec();
    up.extend(held.iter().rev().map(|s| s.up()));
    let mut restore = held;
    restore.extend(mask());
    (up, restore)
}

/// The modifier key-ups `batch` ends with, per key: if the batch is lost, these must still go
/// out, or the modifier stays down system-wide.
pub fn modifier_ups(batch: &[Stroke]) -> Vec<Stroke> {
    MODIFIERS
        .iter()
        .filter_map(|m| batch.iter().rev().find(|s| s.vk == m.0))
        .filter(|s| s.flags & KEYEVENTF_KEYUP != 0)
        .copied()
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Handle the event as usual. `replay`: the last replayed event came through with keys still
    /// held; ask the worker to send them (unless this event starts a new replacement).
    Process { replay: bool },
    /// Swallow it: it is queued and replayed after the replacement. `replay` as in `Process`.
    Hold { replay: bool },
    /// The queue is full: pass it through untouched and reset the engine. A key-up first takes
    /// its still-queued key-downs out of the queue. `replay` as in `Process`.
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
    /// When the last batch was replayed (ms, caller's clock).
    since: u64,
    /// When the running replacement began.
    began: u64,
}

impl Default for Replay {
    fn default() -> Replay {
        Replay {
            held: [Stroke::default(); QUEUE],
            len: 0,
            busy: false,
            sent: 0,
            since: 0,
            began: 0,
        }
    }
}

impl Replay {
    /// The hook got `s`; `replayed`: it carries the `REPLAY` tag. No allocation.
    pub fn event(&mut self, s: Stroke, replayed: bool, now: u64) -> Verdict {
        if replayed {
            self.sent = self.sent.saturating_sub(1);
        }
        let replay = self.due(now);
        if (!self.busy && self.sent == 0 && self.len == 0) || (replayed && !self.busy) {
            return Verdict::Process { replay };
        }
        if self.len == QUEUE {
            if s.flags & KEYEVENTF_KEYUP != 0 {
                self.unhold(s);
            }
            return Verdict::Bypass { replay };
        }
        self.held[self.len] = s;
        self.len += 1;
        Verdict::Hold { replay }
    }

    /// Drops the queued key-downs of the key `up` releases, back to its last queued key-up.
    fn unhold(&mut self, up: Stroke) {
        let mut i = self.len;
        while i > 0 {
            i -= 1;
            let h = self.held[i];
            if h.vk != up.vk || h.scan != up.scan {
                continue;
            }
            if h.flags & KEYEVENTF_KEYUP != 0 {
                break;
            }
            self.held.copy_within(i + 1..self.len, i);
            self.len -= 1;
        }
    }

    /// Nothing of ours is in flight and keys are held: they are due. Also run from a timer, so
    /// a hold ends without a next key event.
    pub fn due(&mut self, now: u64) -> bool {
        if !self.busy && self.sent > 0 && now.saturating_sub(self.since) > HOLD_MS {
            // Only the wait for our replayed events times out, never a running replacement.
            self.sent = 0;
        }
        !self.busy && self.sent == 0 && self.len > 0
    }

    /// Nothing held, running or on its way back.
    pub fn idle(&self) -> bool {
        !self.busy && self.sent == 0 && self.len == 0
    }

    /// The replayed batch did not go out: stop waiting for it.
    pub fn abort(&mut self) {
        self.sent = 0;
    }

    /// The hook handed a replacement to the worker: hold everything until it is done.
    pub fn begin(&mut self, now: u64) {
        self.busy = true;
        self.began = now;
    }

    /// The running replacement is over `BUSY_MS` old: stop holding for it (its held keys become
    /// due). True once, so the caller can reset the engine.
    pub fn expire(&mut self, now: u64) -> bool {
        let stale = self.busy && now.saturating_sub(self.began) > BUSY_MS;
        if stale {
            self.busy = false;
        }
        stale
    }

    /// The held events, to send tagged `REPLAY`. `done`: the worker finished a replacement;
    /// otherwise (a replay request) a replacement started since then keeps them.
    /// Character keys by scan code: the layout switched meanwhile, and its VKs differ (QWERTZ Y
    /// is VK_Z). Everything else by VK: extended keys, Pause (scan 0x45 is NumLock), AltGr's
    /// fake LCtrl (scan 0x21D) and virtual devices (scan 0).
    pub fn take(&mut self, now: u64, done: bool) -> Vec<Stroke> {
        if self.busy && !done {
            return Vec::new();
        }
        let out = self.held[..self.len]
            .iter()
            .map(|&s| {
                let char_key = s.flags & KEYEVENTF_EXTENDEDKEY == 0
                    && crate::keycodes::char_keys().any(|(scan, _)| scan == s.scan);
                match char_key {
                    true => Stroke {
                        vk: 0,
                        flags: s.flags | KEYEVENTF_SCANCODE,
                        ..s
                    },
                    false => s,
                }
            })
            .collect();
        self.busy = false;
        self.sent += self.len;
        self.len = 0;
        self.since = now;
        out
    }
}

/// One `SendInput` call, every event tagged `tag`. False if not all went out (UIPI, a desktop
/// switch).
#[cfg(windows)]
pub fn send(strokes: &[Stroke], tag: usize) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, SendInput, VIRTUAL_KEY,
    };
    if strokes.is_empty() {
        return true;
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
    unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) as usize == inputs.len() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tabswitcher_core::layout::{KeyMap, Lang};

    fn d(vk: u16, scan: u16) -> Stroke {
        Stroke { vk, scan, flags: 0 }
    }

    /// A held stroke as it is replayed.
    fn sc(s: Stroke) -> Stroke {
        Stroke {
            vk: 0,
            flags: s.flags | KEYEVENTF_SCANCODE,
            ..s
        }
    }

    #[test]
    fn replay_goes_by_scan_code() {
        let mut r = Replay::default();
        r.begin(0);
        // QWERTZ Y (VK_Z) by scan code. By VK: an extended Right Arrow key-up, Pause (scan 0x45
        // would be NumLock), AltGr's fake LCtrl (scan 0x21D), a key with no scan code, Shift.
        let y = Stroke::from_hook(0x5A, 0x15, 0);
        let right_up = Stroke::from_hook(0x27, 0x4D, 0x81);
        let pause = Stroke::from_hook(0x13, 0x45, 0);
        let fake_ctrl = Stroke::from_hook(0xA2, 0x21D, 0);
        let raw = d(0x41, 0);
        let shift = d(0xA0, 0x2A);
        let keys = [y, right_up, pause, fake_ctrl, raw, shift];
        for s in keys {
            r.event(s, false, 1);
        }
        let got = r.take(2, true);
        let want = [
            Stroke {
                vk: 0,
                scan: 0x15,
                flags: KEYEVENTF_SCANCODE,
            },
            right_up,
            pause,
            fake_ctrl,
            raw,
            shift,
        ];
        assert_eq!(got, want);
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

    const HOLD: Verdict = Verdict::Hold { replay: false };

    #[test]
    fn replay_keeps_order() {
        let mut r = Replay::default();
        let k = |i: u16| d(0x41 + i, 0x1E);
        assert_eq!(r.event(k(0), false, 0), Verdict::Process { replay: false });
        assert!(r.idle());
        r.begin(0);
        for i in 1..4 {
            assert_eq!(r.event(k(i), false, 10), HOLD);
        }
        assert_eq!(r.take(20, true), [k(1), k(2), k(3)].map(sc));
        // A real key while the replay is on its way waits behind it.
        assert_eq!(r.event(k(1), true, 21), Verdict::Process { replay: false });
        assert_eq!(r.event(k(4), false, 22), HOLD);
        assert_eq!(r.event(k(2), true, 23), Verdict::Process { replay: false });
        // The last replayed event asks for the next batch.
        assert_eq!(r.event(k(3), true, 24), Verdict::Process { replay: true });
        assert_eq!(r.take(25, false), [sc(k(4))]);
        assert_eq!(r.event(k(4), true, 26), Verdict::Process { replay: false });
        assert_eq!(r.event(k(5), false, 27), Verdict::Process { replay: false });
        assert!(r.idle());
    }

    #[test]
    fn replayed_key_starting_a_replacement_holds_the_rest() {
        let mut r = Replay::default();
        let k = |i: u16| d(0x41 + i, 0x1E);
        r.begin(0);
        r.event(k(1), false, 1);
        r.event(k(2), false, 2);
        assert_eq!(r.take(3, true).len(), 2);
        assert_eq!(r.event(k(1), true, 4), Verdict::Process { replay: false });
        r.begin(0); // k(1) was a word boundary
        assert_eq!(r.event(k(2), true, 5), HOLD);
        assert_eq!(r.event(k(3), false, 6), HOLD);
        // A replay request queued before the replacement leaves its keys alone.
        assert!(r.take(7, false).is_empty());
        assert_eq!(r.take(7, true), [k(2), k(3)].map(sc));
    }

    #[test]
    fn hold_times_out_only_waiting_for_replayed_events() {
        let mut r = Replay::default();
        r.begin(0);
        // A slow replacement is never cut short.
        assert_eq!(r.event(d(1, 0), false, 10 * HOLD_MS), HOLD);
        let t = 10 * HOLD_MS;
        assert_eq!(r.take(t, true), [d(1, 0)]);
        // The replayed event never comes back: after HOLD_MS the held keys are due.
        assert_eq!(r.event(d(2, 0), false, t + 1), HOLD);
        assert_eq!(
            r.event(d(3, 0), false, t + HOLD_MS + 1),
            Verdict::Hold { replay: true }
        );
        assert_eq!(r.take(t + HOLD_MS + 2, false), [d(2, 0), d(3, 0)]);
        r.abort();
        assert_eq!(
            r.event(d(4, 0), false, t + HOLD_MS + 3),
            Verdict::Process { replay: false }
        );
    }

    #[test]
    fn bypassed_key_up_drops_its_queued_key_down() {
        let shift = d(0xA0, 0x2A);
        let a = d(0x41, 0x1E);
        let mut r = Replay::default();
        r.begin(0);
        assert_eq!(r.event(shift, false, 1), HOLD);
        assert_eq!(r.event(a, false, 1), HOLD);
        assert_eq!(r.event(a.up(), false, 1), HOLD);
        for _ in 3..QUEUE {
            assert_eq!(r.event(a, false, 1), HOLD); // autorepeat
        }
        assert_eq!(
            r.event(shift.up(), false, 2),
            Verdict::Bypass { replay: false }
        );
        assert_eq!(r.event(a.up(), false, 2), HOLD);
        // The Shift-down is gone; the autorepeat stops at the queued key-up of `a`.
        let got = r.take(3, true);
        assert!(!got.contains(&shift));
        assert_eq!(got.len(), QUEUE);
        assert_eq!(got[..2], [a, a.up()].map(sc));
        // A bypassed key-up drops every autorepeat of its key.
        r.begin(0);
        for _ in 0..QUEUE {
            r.event(a, false, 4);
        }
        assert_eq!(r.event(a.up(), false, 4), Verdict::Bypass { replay: false });
        assert!(r.take(5, true).is_empty());
    }

    #[test]
    fn held_modifiers_are_released_around_the_replacement() {
        assert_eq!(release(|_| false), (vec![], vec![]));
        // Left Ctrl and Right Alt (AltGr): released in reverse, Right Alt as an extended key.
        let (up, down) = release(|vk| matches!(vk, 0xA2 | 0xA5));
        let ctrl = d(0xA2, 0x1D);
        let ralt = Stroke {
            vk: 0xA5,
            scan: 0x38,
            flags: KEYEVENTF_EXTENDEDKEY,
        };
        let [m, mu] = mask();
        assert_eq!(up, [m, mu, ralt.up(), ctrl.up()]);
        assert_eq!(down, [ctrl, ralt, m, mu]);
    }

    #[test]
    fn lost_batch_keeps_its_modifier_key_ups() {
        let shift = d(0xA0, 0x2A);
        let ctrl = d(0xA2, 0x1D);
        let a = d(0x41, 0x1E);
        // Shift ends up, Ctrl ends down, `a` is no modifier.
        let batch = [shift, a, a.up(), ctrl.up(), shift.up(), ctrl];
        assert_eq!(modifier_ups(&batch), [shift.up()]);
    }

    #[test]
    fn hold_ends_on_a_timer() {
        let mut r = Replay::default();
        r.begin(0);
        r.event(d(1, 0), false, 1);
        assert!(!r.due(2)); // the replacement is running
        assert_eq!(r.take(3, true), [d(1, 0)]);
        r.event(d(2, 0), false, 4);
        assert!(!r.due(3 + HOLD_MS)); // waiting for the replayed event
        assert!(r.due(4 + HOLD_MS));
    }

    #[test]
    fn stuck_replacement_releases_the_hold() {
        let a = d(0x41, 0x1E);
        let mut r = Replay::default();
        r.begin(100);
        assert_eq!(r.event(a, false, 100 + BUSY_MS), HOLD);
        assert!(!r.expire(100 + BUSY_MS));
        assert!(r.expire(101 + BUSY_MS));
        assert!(!r.expire(102 + BUSY_MS)); // once
        assert_eq!(
            r.event(a.up(), false, 102 + BUSY_MS),
            Verdict::Hold { replay: true }
        );
        assert_eq!(r.take(103 + BUSY_MS, false), [a, a.up()].map(sc));
    }
}
