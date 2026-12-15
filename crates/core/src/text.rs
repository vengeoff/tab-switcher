use crate::detect::Detector;
use crate::layout::{KeyMap, Lang, Script};

/// Converts the whole text from one active layout to another. When only one script is present,
/// only layouts of another script are targets; of several targets (or with no single script)
/// the reading whose words score higher wins, the first on a tie.
pub fn convert_selection(keymap: &KeyMap, det: &Detector, text: &str) -> (String, Lang) {
    // A letter of some shipped language of the script.
    let has = |s: Script| {
        text.chars()
            .flat_map(char::to_lowercase)
            .any(|c| Lang::ALL.iter().any(|l| l.script() == s && l.is_letter(c)))
    };
    let only = match (has(Script::Latin), has(Script::Cyrillic)) {
        (true, false) => Some(Script::Latin),
        (false, true) => Some(Script::Cyrillic),
        _ => None,
    };
    let langs = keymap.langs();
    let pairs = || {
        langs
            .iter()
            .flat_map(|&f| langs.iter().map(move |&t| (f, t)))
            .filter(|(f, t)| f != t)
    };
    let flip = |&(f, t): &(Lang, Lang)| only.is_some_and(|s| f.script() == s && t.script() != s);
    let pairs: Vec<(Lang, Lang)> = if pairs().any(|p| flip(&p)) {
        pairs().filter(flip).collect()
    } else {
        pairs().collect()
    };
    // Clamped so one implausible word does not make both sums -inf.
    let sum = |s: &str, lang| -> f32 {
        s.split_whitespace()
            .map(|w| det.score(w, lang).max(-10.0))
            .sum()
    };
    let mut best: Option<(String, Lang, f32)> = None;
    for (from, to) in pairs {
        let s = keymap.convert(text, from, to);
        let v = sum(&s, to);
        if best.as_ref().is_none_or(|b| v > b.2) {
            best = Some((s, to, v));
        }
    }
    let (s, l, _) = best.expect("a key map with two layouts");
    (s, l)
}

/// ГОСТ 7.79-2000 system B, except `щ` = `shch` (the strict `shh` is still read back).
const GOST: [(char, &str); 33] = [
    ('а', "a"),
    ('б', "b"),
    ('в', "v"),
    ('г', "g"),
    ('д', "d"),
    ('е', "e"),
    ('ё', "yo"),
    ('ж', "zh"),
    ('з', "z"),
    ('и', "i"),
    ('й', "j"),
    ('к', "k"),
    ('л', "l"),
    ('м', "m"),
    ('н', "n"),
    ('о', "o"),
    ('п', "p"),
    ('р', "r"),
    ('с', "s"),
    ('т', "t"),
    ('у', "u"),
    ('ф', "f"),
    ('х', "x"),
    ('ц', "cz"),
    ('ч', "ch"),
    ('ш', "sh"),
    ('щ', "shch"),
    ('ъ', "``"),
    ('ы', "y`"),
    ('ь', "`"),
    ('э', "e`"),
    ('ю', "yu"),
    ('я', "ya"),
];
/// Latin-only spellings: `c` before i, e, y, j; strict GOST `shh`.
const GOST_EXTRA: [(&str, char); 2] = [("c", 'ц'), ("shh", 'щ')];

fn to_latin(c: char) -> Option<&'static str> {
    let lc = c.to_lowercase().next()?;
    GOST.iter().find(|(r, _)| *r == lc).map(|(_, l)| *l)
}

fn to_cyrillic(lat: &str) -> Option<char> {
    GOST.iter()
        .find(|(_, l)| *l == lat)
        .map(|(r, _)| *r)
        .or_else(|| GOST_EXTRA.iter().find(|(l, _)| *l == lat).map(|(_, r)| *r))
}

/// Cyrillic letters to Latin, Latin letter groups to Cyrillic (greedy longest match); other chars pass.
pub fn transliterate_ru_en(text: &str) -> String {
    let cs: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len() * 2);
    let mut i = 0;
    while i < cs.len() {
        let c = cs[i];
        if let Some(mut lat) = to_latin(c) {
            let next = cs.get(i + 1).copied();
            if lat == "cz"
                && next
                    .and_then(to_latin)
                    .is_some_and(|n| n.starts_with(['i', 'e', 'y', 'j']))
            {
                lat = "c";
            }
            if !c.is_uppercase() {
                out.push_str(lat);
            } else if next.is_some_and(char::is_uppercase)
                || (!next.is_some_and(char::is_alphabetic) && i > 0 && cs[i - 1].is_uppercase())
            {
                out.push_str(&lat.to_uppercase());
            } else {
                let mut l = lat.chars();
                out.extend(l.next().map(|f| f.to_ascii_uppercase()));
                out.push_str(l.as_str());
            }
            i += 1;
            continue;
        }
        let hit = (1..=4).rev().find_map(|n| {
            let seg: String = cs
                .get(i..i + n)?
                .iter()
                .map(char::to_ascii_lowercase)
                .collect();
            to_cyrillic(&seg).map(|r| (n, r))
        });
        match hit {
            Some((n, r)) if c.is_ascii_uppercase() => {
                out.extend(r.to_uppercase());
                i += n;
            }
            Some((n, r)) => {
                out.push(r);
                i += n;
            }
            None => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

/// First letter of each whitespace-separated word upper, the rest lower.
fn title(text: &str) -> String {
    let mut start = true;
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if c.is_whitespace() {
            start = true;
            out.push(c);
        } else if start && c.is_alphabetic() {
            start = false;
            out.extend(c.to_uppercase());
        } else {
            out.extend(c.to_lowercase());
        }
    }
    out
}

/// lower -> Title -> UPPER -> lower; anything mixed -> lower.
pub fn toggle_case(text: &str) -> String {
    let lower = text.to_lowercase();
    if text == lower {
        return title(text);
    }
    let t = title(text);
    if text == t && text != text.to_uppercase() {
        text.to_uppercase()
    } else {
        lower
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Lang::*;

    #[test]
    fn selection_converts_to_the_more_plausible_reading() {
        let (km, d) = (KeyMap::us_russian(), Detector::embedded(Lang::ALL));
        let c = |t| convert_selection(&km, &d, t);
        assert_eq!(c("ghbdtn vbh"), ("привет мир".into(), Ru));
        assert_eq!(c("руддщ цщкдв"), ("hello world".into(), En));
        // Mixed scripts: the whole text goes one way.
        assert_eq!(c("ghbdtn мир"), ("привет мир".into(), Ru));
        assert_eq!(c("hello цщкдв"), ("hello world".into(), En));
        // One script: always flips, even a good word.
        assert_eq!(c("hello"), ("руддщ".into(), Ru));
    }

    #[test]
    fn transliteration_both_directions() {
        for (ru, lat) in [
            ("Щука", "Shchuka"),
            ("ЩУКА", "SHCHUKA"),
            ("Цирк", "Cirk"),
            ("царь", "czar`"),
            ("Объём", "Ob``yom"),
            ("съешь же этих булок", "s``esh` zhe e`tix bulok"),
        ] {
            assert_eq!(transliterate_ru_en(ru), lat);
            assert_eq!(transliterate_ru_en(lat), ru);
        }
        // Strict GOST 7.79 B `shh` is read too; unmapped chars pass through.
        assert_eq!(transliterate_ru_en("shhuka 42!"), "щука 42!");
        // Both directions per char: Latin `h` has no Cyrillic letter.
        assert_eq!(transliterate_ru_en("Ёж hi"), "Yozh hи");
    }

    #[test]
    fn toggle_case_cycles() {
        let mut s = String::from("hello мир");
        for want in ["Hello Мир", "HELLO МИР", "hello мир"] {
            s = toggle_case(&s);
            assert_eq!(s, want);
        }
        assert_eq!(toggle_case("hELLO"), "hello");
        assert_eq!(toggle_case("a"), "A");
        assert_eq!(toggle_case("A"), "a");
    }
}
