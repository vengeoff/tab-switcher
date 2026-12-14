//! Posts synthetic keyboard input planned by `tabswitcher_core::inject`, tagged so the tap
//! ignores it.

use core_graphics::event::{
    CGEvent, CGEventFlags, CGEventTapLocation, CGEventTapProxy, CGKeyCode, EventField,
};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use std::time::Duration;
pub use tabswitcher_core::inject::{Step, plan, text_steps};

/// `EVENT_SOURCE_USER_DATA` of every event we post: "TABS".
pub const TAG: i64 = 0x5441_4253;
/// UTF-16 units per unicode event (`CGEventKeyboardSetUnicodeString`); longer strings are
/// truncated by some apps.
pub const MAX_UNITS: usize = 20;

/// Posts `steps`: through the tap proxy when called from the tap callback (ordered before any
/// queued keystroke), else at the HID level. `original` is the triggering key-down for `Step::Original`.
pub fn post(
    steps: &[Step],
    proxy: Option<CGEventTapProxy>,
    original: Option<&CGEvent>,
    delay_us: u32,
) {
    let Ok(src) = CGEventSource::new(CGEventSourceStateID::Private) else {
        return;
    };
    let send = |keycode: CGKeyCode, down: bool, flags: CGEventFlags, text: Option<&[u16]>| {
        let Ok(ev) = CGEvent::new_keyboard_event(src.clone(), keycode, down) else {
            return;
        };
        ev.set_flags(flags);
        if let Some(t) = text {
            ev.set_string_from_utf16_unchecked(t);
        }
        ev.set_integer_value_field(EventField::EVENT_SOURCE_USER_DATA, TAG);
        match proxy {
            Some(p) => ev.post_from_tap(p),
            None => ev.post(CGEventTapLocation::HID),
        }
    };
    let none = CGEventFlags::CGEventFlagNull;
    for s in steps {
        match s {
            Step::Key(k) => {
                send(*k, true, none, None);
                send(*k, false, none, None);
            }
            Step::Text(t) => {
                send(0, true, none, Some(t));
                send(0, false, none, Some(t));
            }
            Step::Original => {
                if let Some(o) = original {
                    let k = o.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE) as u16;
                    send(k, true, o.get_flags(), None);
                }
            }
        }
        if delay_us > 0 {
            std::thread::sleep(Duration::from_micros(delay_us.into()));
        }
    }
}

/// A shortcut such as ⌘C (`flags` = Command), at the HID level.
pub fn post_shortcut(keycode: u16, flags: CGEventFlags) {
    let Ok(src) = CGEventSource::new(CGEventSourceStateID::Private) else {
        return;
    };
    for down in [true, false] {
        if let Ok(ev) = CGEvent::new_keyboard_event(src.clone(), keycode, down) {
            ev.set_flags(flags);
            ev.set_integer_value_field(EventField::EVENT_SOURCE_USER_DATA, TAG);
            ev.post(CGEventTapLocation::HID);
        }
    }
}
