use std::collections::HashMap;

#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Lang {
    En,
    Ru,
    Uk,
    Be,
    Kk,
    De,
    Pl,
    /// Test-only copy of Ru (same model, alphabet and script): a third language for multi-candidate tests.
    #[cfg(test)]
    Xx,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Script {
    Latin,
    Cyrillic,
}

impl Lang {
    /// Every shipped language; `ALL[i] as usize == i`, so `Lang as usize` indexes per-language tables.
    pub const ALL: &'static [Lang] = &[
        Lang::En,
        Lang::Ru,
        Lang::Uk,
        Lang::Be,
        Lang::Kk,
        Lang::De,
        Lang::Pl,
    ];

    /// ISO 639-1.
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Ru => "ru",
            Lang::Uk => "uk",
            Lang::Be => "be",
            Lang::Kk => "kk",
            Lang::De => "de",
            Lang::Pl => "pl",
            #[cfg(test)]
            Lang::Xx => "xx",
        }
    }

    pub fn from_code(s: &str) -> Option<Lang> {
        Lang::ALL.iter().copied().find(|l| l.code() == s)
    }

    pub fn script(self) -> Script {
        match self {
            Lang::En | Lang::De | Lang::Pl => Script::Latin,
            Lang::Ru | Lang::Uk | Lang::Be | Lang::Kk => Script::Cyrillic,
            #[cfg(test)]
            Lang::Xx => Script::Cyrillic,
        }
    }

    /// Lowercase letters of the alphabet. The single source of truth for alphabet checks.
    pub fn is_letter(self, c: char) -> bool {
        let ru = || ('а'..='я').contains(&c) || c == 'ё';
        match self {
            Lang::En => c.is_ascii_lowercase(),
            Lang::Ru => ru(),
            Lang::Uk => {
                (ru() && !matches!(c, 'ё' | 'ъ' | 'ы' | 'э')) || matches!(c, 'є' | 'і' | 'ї' | 'ґ')
            }
            Lang::Be => (ru() && !matches!(c, 'и' | 'щ' | 'ъ')) || matches!(c, 'і' | 'ў'),
            Lang::Kk => ru() || matches!(c, 'ә' | 'ғ' | 'қ' | 'ң' | 'ө' | 'ұ' | 'ү' | 'һ' | 'і'),
            Lang::De => c.is_ascii_lowercase() || matches!(c, 'ä' | 'ö' | 'ü' | 'ß'),
            Lang::Pl => {
                c.is_ascii_lowercase()
                    || matches!(c, 'ą' | 'ć' | 'ę' | 'ł' | 'ń' | 'ó' | 'ś' | 'ź' | 'ż')
            }
            #[cfg(test)]
            Lang::Xx => Lang::Ru.is_letter(c),
        }
    }

    /// The apostrophe (`'`) is part of words inside them: `don't`, `п'ять`, `з'ява`.
    pub fn apostrophe(self) -> bool {
        matches!(self, Lang::En | Lang::Uk | Lang::Be)
    }
}

/// Upper bound on the languages of one `KeyMap`, so callers can keep per-language data on the stack.
pub const MAX_LANGS: usize = 8;

#[derive(Clone, Default)]
struct Table {
    /// Indexed by keycode: [unshifted, shifted]. An array, not a map: the hot path reads it per key.
    by_key: Vec<[Option<char>; 2]>,
    by_char: HashMap<char, (u16, bool)>,
}

impl Table {
    fn new(rows: &[(u16, char, char)]) -> Table {
        let mut t = Table::default();
        for &(k, lo, hi) in rows {
            let k = k as usize;
            if t.by_key.len() <= k {
                t.by_key.resize(k + 1, [None; 2]);
            }
            t.by_key[k] = [Some(lo), Some(hi)];
        }
        // Chars on several keys: unshifted wins, then earlier row wins.
        for shift in [false, true] {
            for &(k, lo, hi) in rows {
                t.by_char
                    .entry(if shift { hi } else { lo })
                    .or_insert((k, shift));
            }
        }
        t
    }
}

/// (keycode, unshifted char, shifted char).
pub type Row = (u16, char, char);

/// One layout per language: the active language set.
#[derive(Clone)]
pub struct KeyMap {
    langs: Vec<Lang>,
    tables: Vec<Table>,
    /// Option/AltGr level per language (`set_alt`); empty unless set.
    alt: Vec<Table>,
}

impl KeyMap {
    /// Per language, rows: (keycode, unshifted char, shifted char). Built at runtime by crates/mac
    /// via UCKeyTranslate. Panics on a repeated language or more than `MAX_LANGS` tables.
    pub fn new(tables: &[(Lang, &[Row])]) -> KeyMap {
        let langs: Vec<Lang> = tables.iter().map(|t| t.0).collect();
        assert!(langs.len() <= MAX_LANGS, "more than {MAX_LANGS} layouts");
        assert!(
            langs
                .iter()
                .enumerate()
                .all(|(i, l)| !langs[..i].contains(l)),
            "one layout per language"
        );
        KeyMap {
            langs,
            tables: tables.iter().map(|t| Table::new(t.1)).collect(),
            alt: tables.iter().map(|_| Table::new(&[])).collect(),
        }
    }

    /// The active set, in the given order.
    pub fn langs(&self) -> &[Lang] {
        &self.langs
    }

    fn ix(&self, lang: Lang) -> Option<usize> {
        self.langs.iter().position(|&l| l == lang)
    }

    fn table(&self, lang: Lang) -> Option<&Table> {
        Some(&self.tables[self.ix(lang)?])
    }

    /// Sets the Option/AltGr level of `lang` (rows as in `new`). Only typing reads it:
    /// `key_for`, `convert` and `near` do not.
    pub fn set_alt(&mut self, lang: Lang, rows: &[Row]) {
        if let Some(i) = self.ix(lang) {
            self.alt[i] = Table::new(rows);
        }
    }

    pub fn alt_char_for(&self, lang: Lang, keycode: u16, shift: bool) -> Option<char> {
        self.alt[self.ix(lang)?].by_key.get(keycode as usize)?[shift as usize]
    }

    pub fn char_for(&self, lang: Lang, keycode: u16, shift: bool) -> Option<char> {
        self.table(lang)?.by_key.get(keycode as usize)?[shift as usize]
    }

    pub fn key_for(&self, lang: Lang, ch: char) -> Option<(u16, bool)> {
        self.table(lang)?.by_char.get(&ch).copied()
    }

    /// Char-by-char via physical key. Unmapped chars pass through unchanged.
    pub fn convert(&self, text: &str, from: Lang, to: Lang) -> String {
        text.chars()
            .map(|c| {
                self.key_for(from, c)
                    .and_then(|(k, s)| self.char_for(to, k, s))
                    .unwrap_or(c)
            })
            .collect()
    }

    /// Letters of `lang` on the keys physically next to the one typing `c` (typo candidates).
    pub fn near(&self, lang: Lang, c: char) -> impl Iterator<Item = char> + '_ {
        let k = self.key_for(lang, c).map_or(u16::MAX, |k| k.0);
        neighbors(k)
            .into_iter()
            .flatten()
            .filter_map(move |n| self.char_for(lang, n, false))
            .filter(move |&n| lang.is_letter(n))
    }

    /// Fixtures matching macOS ABC + Russian.
    pub fn us_russian() -> KeyMap {
        KeyMap::new(&[(Lang::En, US), (Lang::Ru, RU_MAC)])
    }

    /// Fixtures matching macOS ABC + RussianWin.
    pub fn us_russian_pc() -> KeyMap {
        KeyMap::new(&[(Lang::En, US), (Lang::Ru, RU_PC)])
    }

    /// Fixtures matching the macOS layouts of `langs`: ABC, Russian, Ukrainian-PC, Byelorussian,
    /// Kazakh, German, Polish Pro.
    pub fn mac(langs: &[Lang]) -> KeyMap {
        let rows = |l| match l {
            Lang::En => US,
            Lang::Ru => RU_MAC,
            Lang::Uk => UK_MAC,
            Lang::Be => BE_MAC,
            Lang::Kk => KK_MAC,
            Lang::De => DE_MAC,
            Lang::Pl => PL_MAC,
            #[cfg(test)]
            Lang::Xx => RU_MAC,
        };
        let t: Vec<(Lang, &[Row])> = langs.iter().map(|&l| (l, rows(l))).collect();
        let mut km = KeyMap::new(&t);
        km.set_alt(Lang::Pl, PL_MAC_ALT);
        km
    }

    /// EN plus two copies of RU: `Xx` has `є` where RU has `ё` (multi-candidate tests).
    #[cfg(test)]
    pub(crate) fn en_ru_xx() -> KeyMap {
        let xx: Vec<_> = RU_MAC
            .iter()
            .map(|&r| if r.0 == 42 { (42, 'є', 'Є') } else { r })
            .collect();
        KeyMap::new(&[(Lang::En, US), (Lang::Ru, RU_MAC), (Lang::Xx, &xx)])
    }
}

/// Letter block of the ISO keyboard by rows, as macOS key codes. Each row sits half a key right
/// of the one above: key `i` touches keys `i` and `i + 1` above and `i - 1` and `i` below.
const ROWS: [&[u16]; 3] = [
    &[12, 13, 14, 15, 17, 16, 32, 34, 31, 35, 33, 30],
    &[0, 1, 2, 3, 5, 4, 38, 40, 37, 41, 39, 42],
    &[6, 7, 8, 9, 11, 45, 46, 43, 47, 44],
];

/// Keys physically adjacent to `code` in the letter block: left, right, two above, two below.
pub fn neighbors(code: u16) -> [Option<u16>; 6] {
    let Some((r, i)) = ROWS
        .iter()
        .enumerate()
        .find_map(|(r, row)| Some((r, row.iter().position(|&k| k == code)?)))
    else {
        return [None; 6];
    };
    let at = |r: usize, i: usize| ROWS.get(r)?.get(i).copied();
    let (up, left) = (r.wrapping_sub(1), i.wrapping_sub(1));
    [
        at(r, left),
        at(r, i + 1),
        at(up, i),
        at(up, i + 1),
        at(r + 1, left),
        at(r + 1, i),
    ]
}

// com.apple.keylayout.ABC: dumped via UCKeyTranslate on macOS 26 (ISO keyboard type). Rows: (keycode, unshifted, shifted).
const US: &[(u16, char, char)] = &[
    (0, 'a', 'A'),
    (1, 's', 'S'),
    (2, 'd', 'D'),
    (3, 'f', 'F'),
    (4, 'h', 'H'),
    (5, 'g', 'G'),
    (6, 'z', 'Z'),
    (7, 'x', 'X'),
    (8, 'c', 'C'),
    (9, 'v', 'V'),
    (10, '§', '±'),
    (11, 'b', 'B'),
    (12, 'q', 'Q'),
    (13, 'w', 'W'),
    (14, 'e', 'E'),
    (15, 'r', 'R'),
    (16, 'y', 'Y'),
    (17, 't', 'T'),
    (18, '1', '!'),
    (19, '2', '@'),
    (20, '3', '#'),
    (21, '4', '$'),
    (22, '6', '^'),
    (23, '5', '%'),
    (24, '=', '+'),
    (25, '9', '('),
    (26, '7', '&'),
    (27, '-', '_'),
    (28, '8', '*'),
    (29, '0', ')'),
    (30, ']', '}'),
    (31, 'o', 'O'),
    (32, 'u', 'U'),
    (33, '[', '{'),
    (34, 'i', 'I'),
    (35, 'p', 'P'),
    (37, 'l', 'L'),
    (38, 'j', 'J'),
    (39, '\'', '"'),
    (40, 'k', 'K'),
    (41, ';', ':'),
    (42, '\\', '|'),
    (43, ',', '<'),
    (44, '/', '?'),
    (45, 'n', 'N'),
    (46, 'm', 'M'),
    (47, '.', '>'),
    (50, '`', '~'),
];

// com.apple.keylayout.Russian: dumped via UCKeyTranslate on macOS 26 (ISO keyboard type). Rows: (keycode, unshifted, shifted).
const RU_MAC: &[(u16, char, char)] = &[
    (0, 'ф', 'Ф'),
    (1, 'ы', 'Ы'),
    (2, 'в', 'В'),
    (3, 'а', 'А'),
    (4, 'р', 'Р'),
    (5, 'п', 'П'),
    (6, 'я', 'Я'),
    (7, 'ч', 'Ч'),
    (8, 'с', 'С'),
    (9, 'м', 'М'),
    (10, '>', '<'),
    (11, 'и', 'И'),
    (12, 'й', 'Й'),
    (13, 'ц', 'Ц'),
    (14, 'у', 'У'),
    (15, 'к', 'К'),
    (16, 'н', 'Н'),
    (17, 'е', 'Е'),
    (18, '1', '!'),
    (19, '2', '"'),
    (20, '3', '№'),
    (21, '4', '%'),
    (22, '6', ','),
    (23, '5', ':'),
    (24, '=', '+'),
    (25, '9', '('),
    (26, '7', '.'),
    (27, '-', '_'),
    (28, '8', ';'),
    (29, '0', ')'),
    (30, 'ъ', 'Ъ'),
    (31, 'щ', 'Щ'),
    (32, 'г', 'Г'),
    (33, 'х', 'Х'),
    (34, 'ш', 'Ш'),
    (35, 'з', 'З'),
    (37, 'д', 'Д'),
    (38, 'о', 'О'),
    (39, 'э', 'Э'),
    (40, 'л', 'Л'),
    (41, 'ж', 'Ж'),
    (42, 'ё', 'Ё'),
    (43, 'б', 'Б'),
    (44, '/', '?'),
    (45, 'т', 'Т'),
    (46, 'ь', 'Ь'),
    (47, 'ю', 'Ю'),
    (50, ']', '['),
];

// com.apple.keylayout.RussianWin: dumped via UCKeyTranslate on macOS 26 (ISO keyboard type). Rows: (keycode, unshifted, shifted).
const RU_PC: &[(u16, char, char)] = &[
    (0, 'ф', 'Ф'),
    (1, 'ы', 'Ы'),
    (2, 'в', 'В'),
    (3, 'а', 'А'),
    (4, 'р', 'Р'),
    (5, 'п', 'П'),
    (6, 'я', 'Я'),
    (7, 'ч', 'Ч'),
    (8, 'с', 'С'),
    (9, 'м', 'М'),
    (10, 'ё', 'Ё'),
    (11, 'и', 'И'),
    (12, 'й', 'Й'),
    (13, 'ц', 'Ц'),
    (14, 'у', 'У'),
    (15, 'к', 'К'),
    (16, 'н', 'Н'),
    (17, 'е', 'Е'),
    (18, '1', '!'),
    (19, '2', '"'),
    (20, '3', '№'),
    (21, '4', ';'),
    (22, '6', ':'),
    (23, '5', '%'),
    (24, '=', '+'),
    (25, '9', '('),
    (26, '7', '?'),
    (27, '-', '_'),
    (28, '8', '*'),
    (29, '0', ')'),
    (30, 'ъ', 'Ъ'),
    (31, 'щ', 'Щ'),
    (32, 'г', 'Г'),
    (33, 'х', 'Х'),
    (34, 'ш', 'Ш'),
    (35, 'з', 'З'),
    (37, 'д', 'Д'),
    (38, 'о', 'О'),
    (39, 'э', 'Э'),
    (40, 'л', 'Л'),
    (41, 'ж', 'Ж'),
    (42, '\\', '/'),
    (43, 'б', 'Б'),
    (44, '.', ','),
    (45, 'т', 'Т'),
    (46, 'ь', 'Ь'),
    (47, 'ю', 'Ю'),
    (50, ']', '['),
];

// com.apple.keylayout.Ukrainian-PC: dumped via UCKeyTranslate on macOS 26 (ISO keyboard type, `examples/dump_layouts.rs`).
const UK_MAC: &[Row] = &[
    (0, 'ф', 'Ф'),
    (1, 'і', 'І'),
    (2, 'в', 'В'),
    (3, 'а', 'А'),
    (4, 'р', 'Р'),
    (5, 'п', 'П'),
    (6, 'я', 'Я'),
    (7, 'ч', 'Ч'),
    (8, 'с', 'С'),
    (9, 'м', 'М'),
    (10, '\\', '/'),
    (11, 'и', 'И'),
    (12, 'й', 'Й'),
    (13, 'ц', 'Ц'),
    (14, 'у', 'У'),
    (15, 'к', 'К'),
    (16, 'н', 'Н'),
    (17, 'е', 'Е'),
    (18, '1', '!'),
    (19, '2', '"'),
    (20, '3', '№'),
    (21, '4', ';'),
    (22, '6', ':'),
    (23, '5', '%'),
    (24, '=', '+'),
    (25, '9', '('),
    (26, '7', '?'),
    (27, '-', '_'),
    (28, '8', '*'),
    (29, '0', ')'),
    (30, 'ї', 'Ї'),
    (31, 'щ', 'Щ'),
    (32, 'г', 'Г'),
    (33, 'х', 'Х'),
    (34, 'ш', 'Ш'),
    (35, 'з', 'З'),
    (37, 'д', 'Д'),
    (38, 'о', 'О'),
    (39, 'є', 'Є'),
    (40, 'л', 'Л'),
    (41, 'ж', 'Ж'),
    (42, 'ʼ', '₴'),
    (43, 'б', 'Б'),
    (44, '.', ','),
    (45, 'т', 'Т'),
    (46, 'ь', 'Ь'),
    (47, 'ю', 'Ю'),
    (50, 'ґ', 'Ґ'),
];

// com.apple.keylayout.Byelorussian: dumped via UCKeyTranslate on macOS 26 (ISO keyboard type, `examples/dump_layouts.rs`).
const BE_MAC: &[Row] = &[
    (0, 'ф', 'Ф'),
    (1, 'ы', 'Ы'),
    (2, 'в', 'В'),
    (3, 'а', 'А'),
    (4, 'р', 'Р'),
    (5, 'п', 'П'),
    (6, 'я', 'Я'),
    (7, 'ч', 'Ч'),
    (8, 'с', 'С'),
    (9, 'м', 'М'),
    (10, '’', '+'),
    (11, 'і', 'І'),
    (12, 'й', 'Й'),
    (13, 'ц', 'Ц'),
    (14, 'у', 'У'),
    (15, 'к', 'К'),
    (16, 'н', 'Н'),
    (17, 'е', 'Е'),
    (18, '1', '!'),
    (19, '2', '"'),
    (20, '3', '№'),
    (21, '4', '%'),
    (22, '6', ','),
    (23, '5', ':'),
    (24, '=', '+'),
    (25, '9', '('),
    (26, '7', '.'),
    (27, '-', '_'),
    (28, '8', ';'),
    (29, '0', ')'),
    (30, '\'', '\''),
    (31, 'ў', 'Ў'),
    (32, 'г', 'Г'),
    (33, 'х', 'Х'),
    (34, 'ш', 'Ш'),
    (35, 'з', 'З'),
    (37, 'д', 'Д'),
    (38, 'о', 'О'),
    (39, 'э', 'Э'),
    (40, 'л', 'Л'),
    (41, 'ж', 'Ж'),
    (42, 'ё', 'Ё'),
    (43, 'б', 'Б'),
    (44, '/', '?'),
    (45, 'т', 'Т'),
    (46, 'ь', 'Ь'),
    (47, 'ю', 'Ю'),
    (50, '“', '„'),
];

// com.apple.keylayout.Kazakh: dumped via UCKeyTranslate on macOS 26 (ISO keyboard type, `examples/dump_layouts.rs`).
const KK_MAC: &[Row] = &[
    (0, 'ф', 'Ф'),
    (1, 'ы', 'Ы'),
    (2, 'в', 'В'),
    (3, 'а', 'А'),
    (4, 'р', 'Р'),
    (5, 'п', 'П'),
    (6, 'я', 'Я'),
    (7, 'ч', 'Ч'),
    (8, 'с', 'С'),
    (9, 'м', 'М'),
    (10, '(', ')'),
    (11, 'и', 'И'),
    (12, 'й', 'Й'),
    (13, 'ц', 'Ц'),
    (14, 'у', 'У'),
    (15, 'к', 'К'),
    (16, 'н', 'Н'),
    (17, 'е', 'Е'),
    (18, '"', '!'),
    (19, 'ә', 'Ә'),
    (20, 'і', 'І'),
    (21, 'ң', 'Ң'),
    (22, ',', ';'),
    (23, 'ғ', 'Ғ'),
    (24, 'һ', 'Һ'),
    (25, 'ұ', 'Ұ'),
    (26, '.', ':'),
    (27, 'ө', 'Ө'),
    (28, 'ү', 'Ү'),
    (29, 'қ', 'Қ'),
    (30, 'ъ', 'Ъ'),
    (31, 'щ', 'Щ'),
    (32, 'г', 'Г'),
    (33, 'х', 'Х'),
    (34, 'ш', 'Ш'),
    (35, 'з', 'З'),
    (37, 'д', 'Д'),
    (38, 'о', 'О'),
    (39, 'э', 'Э'),
    (40, 'л', 'Л'),
    (41, 'ж', 'Ж'),
    (42, 'ё', 'Ё'),
    (43, 'б', 'Б'),
    (44, '/', '?'),
    (45, 'т', 'Т'),
    (46, 'ь', 'Ь'),
    (47, 'ю', 'Ю'),
    (50, '[', ']'),
];

// com.apple.keylayout.German: dumped via UCKeyTranslate on macOS 26 (ISO keyboard type, `examples/dump_layouts.rs`).
const DE_MAC: &[Row] = &[
    (0, 'a', 'A'),
    (1, 's', 'S'),
    (2, 'd', 'D'),
    (3, 'f', 'F'),
    (4, 'h', 'H'),
    (5, 'g', 'G'),
    (6, 'y', 'Y'),
    (7, 'x', 'X'),
    (8, 'c', 'C'),
    (9, 'v', 'V'),
    (10, '^', '°'),
    (11, 'b', 'B'),
    (12, 'q', 'Q'),
    (13, 'w', 'W'),
    (14, 'e', 'E'),
    (15, 'r', 'R'),
    (16, 'z', 'Z'),
    (17, 't', 'T'),
    (18, '1', '!'),
    (19, '2', '"'),
    (20, '3', '§'),
    (21, '4', '$'),
    (22, '6', '&'),
    (23, '5', '%'),
    (24, '´', '`'),
    (25, '9', ')'),
    (26, '7', '/'),
    (27, 'ß', '?'),
    (28, '8', '('),
    (29, '0', '='),
    (30, '+', '*'),
    (31, 'o', 'O'),
    (32, 'u', 'U'),
    (33, 'ü', 'Ü'),
    (34, 'i', 'I'),
    (35, 'p', 'P'),
    (37, 'l', 'L'),
    (38, 'j', 'J'),
    (39, 'ä', 'Ä'),
    (40, 'k', 'K'),
    (41, 'ö', 'Ö'),
    (42, '#', '\''),
    (43, ',', ';'),
    (44, '-', '_'),
    (45, 'n', 'N'),
    (46, 'm', 'M'),
    (47, '.', ':'),
    (50, '<', '>'),
];

// com.apple.keylayout.PolishPro: dumped via UCKeyTranslate on macOS 26 (ISO keyboard type, `examples/dump_layouts.rs`).
const PL_MAC: &[Row] = &[
    (0, 'a', 'A'),
    (1, 's', 'S'),
    (2, 'd', 'D'),
    (3, 'f', 'F'),
    (4, 'h', 'H'),
    (5, 'g', 'G'),
    (6, 'z', 'Z'),
    (7, 'x', 'X'),
    (8, 'c', 'C'),
    (9, 'v', 'V'),
    (10, '§', '£'),
    (11, 'b', 'B'),
    (12, 'q', 'Q'),
    (13, 'w', 'W'),
    (14, 'e', 'E'),
    (15, 'r', 'R'),
    (16, 'y', 'Y'),
    (17, 't', 'T'),
    (18, '1', '!'),
    (19, '2', '@'),
    (20, '3', '#'),
    (21, '4', '$'),
    (22, '6', '^'),
    (23, '5', '%'),
    (24, '=', '+'),
    (25, '9', '('),
    (26, '7', '&'),
    (27, '-', '_'),
    (28, '8', '*'),
    (29, '0', ')'),
    (30, ']', '}'),
    (31, 'o', 'O'),
    (32, 'u', 'U'),
    (33, '[', '{'),
    (34, 'i', 'I'),
    (35, 'p', 'P'),
    (37, 'l', 'L'),
    (38, 'j', 'J'),
    (39, '\'', '"'),
    (40, 'k', 'K'),
    (41, ';', ':'),
    (42, '\\', '|'),
    (43, ',', '<'),
    (44, '/', '?'),
    (45, 'n', 'N'),
    (46, 'm', 'M'),
    (47, '.', '>'),
    (50, '`', '~'),
];

// Its Option level, the rows typing a Polish letter unshifted.
const PL_MAC_ALT: &[Row] = &[
    (0, 'ą', 'Ą'),
    (1, 'ś', 'Ś'),
    // As dumped: Option+F types ń too (Option+N is the documented key), Shift+Option+F ž.
    (3, 'ń', 'ž'),
    (6, 'ż', 'Ż'),
    (7, 'ź', 'Ź'),
    (8, 'ć', 'Ć'),
    (14, 'ę', 'Ę'),
    (31, 'ó', 'Ó'),
    (37, 'ł', 'Ł'),
    (45, 'ń', 'Ń'),
];

// TODO(Task 40): Windows equivalents (Ukrainian Enhanced, Belarusian, Kazakh, German, Polish Programmers).

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words() {
        for km in [KeyMap::us_russian(), KeyMap::us_russian_pc()] {
            let c = |s, f, t| km.convert(s, f, t);
            assert_eq!(c("ghbdtn", Lang::En, Lang::Ru), "привет");
            assert_eq!(c("Ghbdtn", Lang::En, Lang::Ru), "Привет");
            assert_eq!(c("руддщ", Lang::Ru, Lang::En), "hello");
            assert_eq!(c("vbh", Lang::En, Lang::Ru), "мир");
            assert_eq!(c(",", Lang::En, Lang::Ru), "б");
            assert_eq!(c("ntcn123", Lang::En, Lang::Ru), "тест123");
            assert_eq!(c("a€😀b", Lang::En, Lang::Ru), "ф€😀и");
        }
    }

    #[test]
    fn near_keys() {
        let km = KeyMap::us_russian();
        let near = |l, c| km.near(l, c).collect::<String>();
        assert_eq!(near(Lang::En, 'a'), "sqwz");
        assert_eq!(near(Lang::En, 'g'), "fhtyvb");
        assert_eq!(near(Lang::En, 'p'), "ol");
        assert_eq!(near(Lang::Ru, 'в'), "ыаукчс");
        assert_eq!(near(Lang::Ru, 'ж'), "дэзхю");
        assert_eq!(near(Lang::En, '1'), "");
    }

    #[test]
    fn layouts_differ() {
        let (mac, pc) = (KeyMap::us_russian(), KeyMap::us_russian_pc());
        assert_eq!(mac.char_for(Lang::Ru, 42, false), Some('ё'));
        assert_eq!(pc.char_for(Lang::Ru, 10, false), Some('ё'));
        assert_eq!(mac.char_for(Lang::Ru, 22, true), Some(','));
        assert_eq!(pc.char_for(Lang::Ru, 22, true), Some(':'));
    }

    #[test]
    fn round_trip_all_mapped() {
        for (km, ru) in [
            (KeyMap::us_russian(), RU_MAC),
            (KeyMap::us_russian_pc(), RU_PC),
        ] {
            for (from, to, rows) in [(Lang::En, Lang::Ru, US), (Lang::Ru, Lang::En, ru)] {
                for &(_, lo, hi) in rows {
                    for ch in [lo, hi] {
                        let Some((k, s)) = km.key_for(from, ch) else {
                            panic!("{ch} unmapped")
                        };
                        let there = km.char_for(to, k, s).unwrap();
                        // Chars sharing a key-pair with another char can't be inverted (e.g. Ru ',').
                        if km.key_for(to, there) == Some((k, s)) {
                            let s_in = ch.to_string();
                            let out = km.convert(&km.convert(&s_in, from, to), to, from);
                            assert_eq!(out, s_in);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn codes_and_indexes() {
        for (i, &l) in Lang::ALL.iter().enumerate() {
            assert_eq!(l as usize, i);
            assert_eq!(Lang::from_code(l.code()), Some(l));
        }
        assert_eq!(Lang::from_code("fr"), None);
        assert_eq!(Lang::from_code("EN"), None);
        assert!(Lang::Ru.is_letter('ё') && !Lang::Ru.is_letter('Ё') && !Lang::En.is_letter('я'));
        let km = KeyMap::new(&[(Lang::Ru, RU_MAC), (Lang::En, US)]);
        assert_eq!(km.langs(), [Lang::Ru, Lang::En]);
        assert_eq!(km.char_for(Lang::Xx, 0, false), None);
    }

    #[test]
    fn fixtures_type_every_letter() {
        for &l in Lang::ALL {
            let km = KeyMap::mac(&[l]);
            for c in (0..0x500)
                .filter_map(char::from_u32)
                .filter(|&c| l.is_letter(c))
            {
                let alt = (0..=50).any(|k| km.alt_char_for(l, k, false) == Some(c));
                assert!(km.key_for(l, c).is_some() || alt, "{l:?} {c}");
            }
        }
        let km = KeyMap::mac(&[Lang::En, Lang::Uk, Lang::Be, Lang::Kk, Lang::De]);
        let c = |s, l| km.convert(s, Lang::En, l);
        assert_eq!(c("ghbdsn", Lang::Uk), "привіт");
        assert_eq!(c("lpzreq", Lang::Be), "дзякуй");
        assert_eq!(c("c2ktv", Lang::Kk), "сәлем");
        assert_eq!(c("[ber", Lang::De), "über");
        assert_eq!(c("Zes", Lang::De), "Yes");
    }

    #[test]
    fn alt_level() {
        let km = KeyMap::mac(&[Lang::Ru, Lang::Pl]);
        assert_eq!(km.alt_char_for(Lang::Pl, 6, false), Some('ż'));
        assert_eq!(km.alt_char_for(Lang::Pl, 37, true), Some('Ł'));
        assert_eq!(km.char_for(Lang::Pl, 6, false), Some('z'));
        assert_eq!(km.alt_char_for(Lang::Ru, 6, false), None);
        // shortcut: alt-only chars pass a convert unchanged (key_for reads the base level only).
        assert_eq!(km.convert("żaba", Lang::Pl, Lang::Ru), "żфиф");
    }

    #[test]
    fn letters_round_trip_always() {
        let km = KeyMap::us_russian_pc();
        let ru = "йцукенгшщзхъфывапролджэячсмитьбюёЙЦУКЕНГШЩЗХЪФЫВАПРОЛДЖЭЯЧСМИТЬБЮЁ";
        assert_eq!(ru.chars().count(), 66);
        assert_eq!(
            km.convert(&km.convert(ru, Lang::Ru, Lang::En), Lang::En, Lang::Ru),
            ru
        );
    }
}
