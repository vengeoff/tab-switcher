//! Synthetic input plan: turns an engine action into OS-neutral steps. The platform layer
//! (crates/mac `inject::post`, the Windows `SendInput` port) sends them.

use crate::layout::{KeyMap, Lang};

const BACKSPACE: u16 = 51;
const TAB: u16 = 48;
const RETURN: u16 = 36;
/// Space, Tab, Return, keypad Enter: reposted as a copy of the original key.
const WHITESPACE: [u16; 4] = [49, 48, 36, 76];

#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// A key press (down + up) with no modifiers.
    Key(u16),
    /// A unicode string event (down + up).
    Text(Vec<u16>),
    /// Key-down copy of the triggering event.
    Original,
}

/// Text as unicode events of at most `max_units` UTF-16 units (a surrogate pair is never split,
/// so with `max_units == 1` it is one 2-unit step); Tab and newline as real keys so apps
/// treat them as keys.
pub fn text_steps(steps: &mut Vec<Step>, text: &str, max_units: usize) {
    let mut buf: Vec<u16> = Vec::new();
    for c in text.chars() {
        let key = match c {
            '\t' => Some(TAB),
            '\n' => Some(RETURN),
            _ => None,
        };
        if (key.is_some() || buf.len() + c.len_utf16() > max_units) && !buf.is_empty() {
            steps.push(Step::Text(std::mem::take(&mut buf)));
        }
        match key {
            Some(k) => steps.push(Step::Key(k)),
            None => buf.extend_from_slice(c.encode_utf16(&mut [0; 2])),
        }
    }
    if !buf.is_empty() {
        steps.push(Step::Text(buf));
    }
}

/// Steps for `Action::Replace`. `repost`: the triggering key (keycode, shift, caps); a letter or
/// punctuation key is typed as its char in `layout` (the layout after the switch), so it does not
/// depend on when the system finishes switching. `max_units`: see `text_steps`.
pub fn plan(
    delete: usize,
    insert: &str,
    repost: Option<(u16, bool, bool)>,
    layout: Lang,
    km: &KeyMap,
    max_units: usize,
) -> Vec<Step> {
    let mut steps: Vec<Step> = (0..delete).map(|_| Step::Key(BACKSPACE)).collect();
    let mut text = insert.to_string();
    let mut original = false;
    if let Some((k, shift, caps)) = repost {
        match km
            .char_for(layout, k, shift)
            .filter(|_| !WHITESPACE.contains(&k))
        {
            Some(c) if c.is_alphabetic() => {
                text.push(km.char_for(layout, k, shift || caps).unwrap_or(c))
            }
            Some(c) => text.push(c),
            None => original = true,
        }
    }
    text_steps(&mut steps, &text, max_units);
    if original {
        steps.push(Step::Original);
    }
    steps
}

#[cfg(test)]
mod tests {
    use super::*;
    use Lang::*;

    fn t(s: &str) -> Step {
        Step::Text(s.encode_utf16().collect())
    }

    fn km() -> KeyMap {
        KeyMap::us_russian()
    }

    #[test]
    fn boundary_switch_reposts_space_as_original() {
        // "ghbdtn " -> "привет ": space (49) is a copy of the original key.
        let p = plan(6, "привет", Some((49, false, false)), Ru, &km(), 20);
        let mut want: Vec<Step> = (0..6).map(|_| Step::Key(51)).collect();
        want.extend([t("привет"), Step::Original]);
        assert_eq!(p, want);
        for k in [48, 36, 76] {
            assert_eq!(
                plan(0, "", Some((k, false, false)), Ru, &km(), 20),
                [Step::Original]
            );
        }
    }

    #[test]
    fn letter_trigger_typed_in_new_layout() {
        // Early switch on "ghbd": 3 deleted, "при" typed, then the 'd' key (2) as RU 'в'.
        let p = plan(3, "при", Some((2, false, false)), Ru, &km(), 20);
        assert_eq!(p[3..], [t("прив")]);
        // Shift and Caps Lock give capitals; Caps does not shift digits/punctuation.
        assert_eq!(
            plan(0, "", Some((17, true, false)), Ru, &km(), 20),
            [t("Е")]
        );
        assert_eq!(
            plan(0, "", Some((17, false, true)), Ru, &km(), 20),
            [t("Е")]
        );
        assert_eq!(
            plan(0, "", Some((18, false, true)), Ru, &km(), 20),
            [t("1")]
        );
        // Punctuation boundary: ',' key (43) in EN after switching back from RU.
        assert_eq!(
            plan(0, "hello", Some((43, false, false)), En, &km(), 20),
            [t("hello,")]
        );
        // Unmapped key: falls back to the original event.
        assert_eq!(
            plan(0, "x", Some((100, false, false)), En, &km(), 20),
            [t("x"), Step::Original]
        );
    }

    #[test]
    fn no_repost_and_whitespace_in_insert() {
        // on_convert_last: word plus its tail, no repost.
        assert_eq!(
            plan(2, "да \t\n", None, Ru, &km(), 20),
            [
                Step::Key(51),
                Step::Key(51),
                t("да "),
                Step::Key(48),
                Step::Key(36)
            ]
        );
        assert!(plan(0, "", None, En, &km(), 20).is_empty());
    }

    #[test]
    fn chunks_of_20_units_never_split_surrogates() {
        let s = "a".repeat(19) + "😀" + &"b".repeat(25);
        let mut steps = Vec::new();
        text_steps(&mut steps, &s, 20);
        let lens: Vec<usize> = steps
            .iter()
            .map(|s| match s {
                Step::Text(u) => u.len(),
                _ => panic!(),
            })
            .collect();
        assert_eq!(lens, [19, 20, 7]);
        let joined: Vec<u16> = steps
            .iter()
            .flat_map(|s| match s {
                Step::Text(u) => u.clone(),
                _ => vec![],
            })
            .collect();
        assert_eq!(String::from_utf16(&joined).unwrap(), s);
    }

    #[test]
    fn one_unit_per_step_keeps_surrogate_pairs() {
        // Windows: one INPUT pair per UTF-16 unit, but a pair is never split across steps.
        let mut steps = Vec::new();
        text_steps(&mut steps, "ab😀\tc", 1);
        assert_eq!(steps, [t("a"), t("b"), t("😀"), Step::Key(48), t("c")]);
    }
}
