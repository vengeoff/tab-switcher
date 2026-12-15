use crate::detect::{PairMode, pair_mode};
use crate::layout::Lang;
use serde::{Deserialize, Deserializer};
use std::collections::BTreeMap;

/// Each extra candidate language adds false switches and `decide` cost.
pub const MAX_LANGUAGES: usize = 4;

/// Languages chosen automatically: from the current layout's language (else each installed one
/// in turn), every installed language that is an Auto pair with all chosen so far. A
/// `ManualOnly` partner (UK next to RU) would cut recall of the pairs around it: it is only
/// added by hand. None if no two installed languages are an Auto pair.
pub fn auto_languages(cur: Option<Lang>, installed: &[Lang]) -> Option<Vec<Lang>> {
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

/// `settings.toml`. v1 files load through `#[serde(default)]`; `Store::load` raises `version`
/// to `Settings::VERSION`. Unknown keys are ignored, so an older build reads a newer file and
/// keeps its own fields.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Settings {
    pub version: u32,
    pub enabled: bool,
    pub auto_switch: bool,
    pub early_switch: bool,
    pub fix_two_capitals: bool,
    pub learning: bool,
    pub sound: bool,
    /// Bundle ids. Kept next to `apps` so a downgrade still sees the "off" list.
    pub excluded_apps: Vec<String>,
    pub hotkey_convert_last: String,
    pub hotkey_convert_selection: String,
    pub hotkey_transliterate: String,
    pub hotkey_toggle_case: String,
    pub hotkey_pause: String,
    /// Per-event delay for synthetic events.
    pub key_delay_us: u32,
    /// Active set; empty = auto (installed layouts with a model, at most `MAX_LANGUAGES`).
    #[serde(deserialize_with = "known_langs")]
    pub languages: Vec<Lang>,
    /// Chosen input source per language: macOS TIS id, Windows HKL hex ("04190419").
    #[serde(deserialize_with = "known_layouts")]
    pub layouts: BTreeMap<Lang, String>,
    /// Per-app profiles by bundle id / exe name (Task 27).
    pub apps: BTreeMap<String, AppProfile>,
    /// Low-confidence hint (Task 29).
    pub hint: bool,
    /// Windows: watch UI Automation focus to find password fields in browsers. It turns on the
    /// accessibility tree in Chromium browsers, which costs them memory and CPU.
    pub browser_passwords: bool,
}

/// Per-app overrides (Task 27). `excluded_apps` stays the "off completely" list.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AppProfile {
    /// No automatic switch; the hotkeys still work.
    pub manual_only: bool,
    /// Overrides `Settings::early_switch`.
    pub early_switch: Option<bool>,
    /// A higher margin and no early switch.
    pub strict: bool,
    /// Overrides `Settings::key_delay_us` (Electron and Java apps drop fast synthetic events).
    pub key_delay_us: Option<u32>,
}

/// Terminals and code editors type commands and identifiers: strict unless the user has a
/// profile of their own. A trailing `*` matches a prefix; case is ignored (Windows exe names).
pub const BUILTIN_STRICT: [&str; 7] = [
    "com.apple.Terminal",
    "com.googlecode.iterm2",
    "com.microsoft.VSCode",
    "dev.zed.Zed",
    "com.jetbrains.*",
    "windowsterminal.exe",
    "code.exe",
];

/// Language codes this build does not know (a file from a newer build) are dropped, not fatal:
/// a parse error would quarantine the whole file.
fn known_langs<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Lang>, D::Error> {
    let codes = Vec::<String>::deserialize(d)?;
    let mut v: Vec<Lang> = Vec::new();
    for l in codes.iter().filter_map(|c| Lang::from_code(c)) {
        if !v.contains(&l) {
            v.push(l);
        }
    }
    Ok(v)
}

fn known_layouts<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<Lang, String>, D::Error> {
    let m = BTreeMap::<String, String>::deserialize(d)?;
    Ok(m.into_iter()
        .filter_map(|(c, id)| Some((Lang::from_code(&c)?, id)))
        .collect())
}

impl Settings {
    pub const VERSION: u32 = 2;

    /// Checked on every change (`Session::update`).
    pub fn validate(&self) -> Result<(), String> {
        if self.languages.len() > MAX_LANGUAGES {
            return Err(format!("at most {MAX_LANGUAGES} languages can be active"));
        }
        if self.languages.len() == 1 {
            return Err("at least 2 languages must be active".into());
        }
        if (1..self.languages.len()).any(|i| self.languages[..i].contains(&self.languages[i])) {
            return Err("a language is listed twice".into());
        }
        Ok(())
    }

    /// The user's profile of `app`, else the built-in one, else the defaults.
    pub fn profile(&self, app: &str) -> AppProfile {
        // Case ignored: Windows exe names (`Code.exe`) come in any case.
        if let Some(p) = self.apps.get(app).or_else(|| {
            self.apps
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(app))
                .map(|(_, p)| p)
        }) {
            return *p;
        }
        let builtin = |p: &str| match p.strip_suffix('*') {
            Some(pre) => app
                .get(..pre.len())
                .is_some_and(|a| a.eq_ignore_ascii_case(pre)),
            None => app.eq_ignore_ascii_case(p),
        };
        AppProfile {
            strict: BUILTIN_STRICT.iter().any(|p| builtin(p)),
            ..AppProfile::default()
        }
    }
}

impl Default for Settings {
    fn default() -> Settings {
        // Windows: Ctrl+Alt is AltGr on PL/DE layouts. Punto Switcher's keys instead: nothing in
        // Windows, Office or browsers binds Pause (F15) or Scroll Lock (F14) with Shift or Alt;
        // Ctrl+Pause is Break, Ctrl+Scroll Lock a crash-dump trigger. Double Shift stays.
        let [selection, transliterate, toggle_case, pause] = if cfg!(windows) {
            ["shift+113", "opt+107", "opt+113", "shift+107"]
        } else {
            ["opt+shift+49", "ctrl+opt+17", "ctrl+opt+8", "ctrl+opt+35"]
        };
        Settings {
            version: Settings::VERSION,
            enabled: true,
            auto_switch: true,
            early_switch: true,
            fix_two_capitals: true,
            learning: true,
            sound: false,
            excluded_apps: Vec::new(),
            hotkey_convert_last: "double:shift".into(),
            hotkey_convert_selection: selection.into(),
            hotkey_transliterate: transliterate.into(),
            hotkey_toggle_case: toggle_case.into(),
            hotkey_pause: pause.into(),
            key_delay_us: 0,
            languages: Vec::new(),
            layouts: BTreeMap::new(),
            apps: BTreeMap::new(),
            hint: false,
            browser_passwords: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_languages_take_auto_pairs_from_the_current_layout() {
        use Lang::*;
        let all = [En, Ru, Uk, Be, Kk, De, Pl];
        assert_eq!(auto_languages(Some(En), &all), Some(vec![En, Ru]));
        assert_eq!(auto_languages(None, &all), Some(vec![En, Ru]));
        assert_eq!(auto_languages(Some(Uk), &[En, Ru, Uk]), Some(vec![En, Uk]));
        assert_eq!(
            auto_languages(Some(De), &[En, Ru, De, Pl]),
            Some(vec![Ru, De])
        );
        assert_eq!(auto_languages(Some(Kk), &[En, Ru, Kk]), Some(vec![En, Ru]));
        assert_eq!(auto_languages(Some(En), &[En, Kk]), None);
    }

    #[test]
    fn profile_user_then_builtin_then_default() {
        let mut s = Settings::default();
        for app in ["com.microsoft.VSCode", "com.jetbrains.intellij", "Code.exe"] {
            assert!(s.profile(app).strict, "{app}");
        }
        for app in ["com.jetbrains", "com.apple.Safari", ""] {
            assert_eq!(s.profile(app), AppProfile::default(), "{app}");
        }
        let own = AppProfile {
            manual_only: true,
            ..AppProfile::default()
        };
        s.apps.insert("com.microsoft.VSCode".into(), own);
        assert_eq!(s.profile("com.microsoft.VSCode"), own);
        s.apps.insert("Code.exe".into(), own);
        assert_eq!(s.profile("code.exe"), own);
    }

    #[test]
    fn languages_dedupe_and_validate() {
        let s: Settings = toml::from_str("languages = [\"ru\", \"en\", \"ru\", \"zz\"]").unwrap();
        assert_eq!(s.languages, [Lang::Ru, Lang::En]);
        assert!(s.validate().is_ok());
        for bad in [vec![Lang::Ru], vec![Lang::Ru, Lang::En, Lang::Ru]] {
            let s = Settings {
                languages: bad,
                ..Settings::default()
            };
            assert!(s.validate().is_err());
        }
    }
}
