//! Selected text for the selection hotkeys: Accessibility first, else ⌘C with the pasteboard
//! saved and restored. The replacement is typed over the selection.

use crate::inject;
use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::string::{CFString, CFStringRef};
use core_graphics::event::CGEventFlags;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::ProtocolObject;
use objc2_app_kit::{NSPasteboard, NSPasteboardItem, NSPasteboardTypeString};
use objc2_foundation::{NSArray, NSData, NSString};
use std::thread::sleep;
use std::time::Duration;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXUIElementCreateSystemWide() -> CFTypeRef;
    fn AXUIElementCopyAttributeValue(el: CFTypeRef, attr: CFStringRef, out: *mut CFTypeRef) -> i32;
    fn CGEventSourceFlagsState(state: i32) -> u64;
}

const KEY_C: u16 = 8;
const HID_SYSTEM_STATE: i32 = 1;
const TICK: Duration = Duration::from_millis(10);

fn ax_attr(el: &CFType, name: &str) -> Option<CFType> {
    let mut out: CFTypeRef = std::ptr::null();
    let name = CFString::new(name);
    // SAFETY: `el` is an AXUIElement; on success `out` holds a +1 reference.
    let err = unsafe {
        AXUIElementCopyAttributeValue(el.as_CFTypeRef(), name.as_concrete_TypeRef(), &mut out)
    };
    // SAFETY: non-null result owned by us (Copy rule).
    (err == 0 && !out.is_null()).then(|| unsafe { CFType::wrap_under_create_rule(out) })
}

/// `Some("")` when the focused element reports no selection; None when Accessibility cannot tell.
fn ax_selected() -> Option<String> {
    // SAFETY: returns a +1 AXUIElement.
    let sys = unsafe { CFType::wrap_under_create_rule(AXUIElementCreateSystemWide()) };
    let focused = ax_attr(&sys, "AXFocusedUIElement")?;
    let text = ax_attr(&focused, "AXSelectedText")?;
    text.downcast::<CFString>().map(|s| s.to_string())
}

type Saved = Vec<Vec<(Retained<NSString>, Retained<NSData>)>>;

fn save(pb: &NSPasteboard) -> Saved {
    let items = pb.pasteboardItems().map(|a| a.to_vec()).unwrap_or_default();
    items
        .iter()
        .map(|it| {
            it.types()
                .to_vec()
                .into_iter()
                .filter_map(|t| it.dataForType(&t).map(|d| (t, d)))
                .collect()
        })
        .collect()
}

fn restore(pb: &NSPasteboard, saved: &Saved) {
    pb.clearContents();
    let items: Vec<_> = saved
        .iter()
        .map(|types| {
            let item = NSPasteboardItem::new();
            for (t, d) in types {
                item.setData_forType(d, t);
            }
            ProtocolObject::from_retained(item)
        })
        .collect();
    if !items.is_empty() {
        pb.writeObjects(&NSArray::from_retained_slice(&items));
    }
}

/// Puts the saved pasteboard back on drop (panics included), but only if something was
/// written to it since `count`: an unchanged pasteboard is left alone.
struct Restore<'a> {
    pb: &'a NSPasteboard,
    saved: Saved,
    count: isize,
}

impl Drop for Restore<'_> {
    fn drop(&mut self) {
        if self.pb.changeCount() != self.count {
            restore(self.pb, &self.saved);
        }
    }
}

/// Polls `moved` every `tick`, at most `total` times. True when it turned true within the first
/// `answer` polls; a later change only ends the polling (too late to use, but the caller's
/// `Restore` still sees it).
fn copied(mut moved: impl FnMut() -> bool, answer: u32, total: u32, tick: Duration) -> bool {
    (0..total)
        .find(|_| {
            sleep(tick);
            moved()
        })
        .is_some_and(|i| i < answer)
}

/// Worth replacing: non-empty, one line, no Tab. Editors (VS Code, Electron apps) copy the
/// whole line without a selection, a typed Return may send a chat message, a Tab may move focus.
fn usable(text: &str) -> bool {
    !text.is_empty() && !text.contains(['\n', '\r', '\t'])
}

/// Waits (up to 1 s) until the user lets go of the hotkey's modifiers, so they do not mix
/// into ⌘C or the typed text.
fn wait_modifiers_released() {
    let mods = CGEventFlags::CGEventFlagCommand
        | CGEventFlags::CGEventFlagControl
        | CGEventFlags::CGEventFlagAlternate
        | CGEventFlags::CGEventFlagShift;
    for _ in 0..100 {
        // SAFETY: plain query of the HID modifier state.
        let held =
            CGEventFlags::from_bits_truncate(unsafe { CGEventSourceFlagsState(HID_SYSTEM_STATE) });
        if !held.intersects(mods) {
            return;
        }
        sleep(TICK);
    }
}

/// Replaces the selection with `f(selected)` by typing it. Without a selection nothing happens;
/// neither when the selection holds a line break or a Tab. A pasteboard used by the fallback is
/// restored on every path.
pub fn replace(f: impl FnOnce(&str) -> String, delay_us: u32) {
    wait_modifiers_released();
    autoreleasepool(|_| {
        let pb = NSPasteboard::generalPasteboard();
        // Declared after `pb`, so it restores the pasteboard before `pb` goes away.
        let _restore: Restore;
        let text = match ax_selected() {
            Some(t) => t,
            None => {
                let count = pb.changeCount();
                _restore = Restore {
                    pb: &pb,
                    saved: save(&pb),
                    count,
                };
                inject::post_shortcut(KEY_C, CGEventFlags::CGEventFlagCommand);
                // shortcut: 500 ms for the app to answer ⌘C; slower apps ignore the hotkey.
                if !copied(|| pb.changeCount() != count, 50, 200, TICK) {
                    return;
                }
                // SAFETY: reading an AppKit constant.
                let ty = unsafe { NSPasteboardTypeString };
                pb.stringForType(ty)
                    .map(|s| s.to_string())
                    .unwrap_or_default()
            }
        };
        if !usable(&text) {
            return;
        }
        let out = f(&text);
        if out != text {
            let mut steps = Vec::new();
            inject::text_steps(&mut steps, &out, inject::MAX_UNITS);
            inject::post(&steps, None, None, delay_us);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `copied` with a pasteboard that changes on poll `at` (None: never); returns the result
    /// and how many polls ran.
    fn run(at: Option<u32>) -> (bool, u32) {
        let mut n = 0;
        let r = copied(
            || {
                n += 1;
                Some(n) == at
            },
            5,
            20,
            Duration::ZERO,
        );
        (r, n)
    }

    #[test]
    fn copy_in_time_late_or_never() {
        assert_eq!(run(Some(1)), (true, 1));
        assert_eq!(run(Some(5)), (true, 5));
        // Too late to use, but polling stops at the change (the guard then restores).
        assert_eq!(run(Some(6)), (false, 6));
        assert_eq!(run(None), (false, 20));
    }

    #[test]
    fn selection_must_be_one_line_without_tabs() {
        assert!(usable("ghbdtn"));
        assert!(usable("ghbdtn vbh"));
        assert!(!usable("a\nb"));
        assert!(!usable("a\r"));
        assert!(!usable("a\tb"));
        assert!(!usable(""));
    }
}
