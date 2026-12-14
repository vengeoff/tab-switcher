use crate::layout::Lang;
use serde::{Deserialize, Deserializer};
use std::collections::BTreeMap;

/// Each extra candidate language adds false switches and `decide` cost.
pub const MAX_LANGUAGES: usize = 4;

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
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AppProfile {
    pub manual_only: bool,
    pub early_switch: Option<bool>,
    pub strict: bool,
    pub key_delay_us: Option<u32>,
}

/// Language codes this build does not know (a file from a newer build) are dropped, not fatal:
/// a parse error would quarantine the whole file.
fn known_langs<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Lang>, D::Error> {
    let codes = Vec::<String>::deserialize(d)?;
    Ok(codes.iter().filter_map(|c| Lang::from_code(c)).collect())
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
        Ok(())
    }
}

impl Default for Settings {
    fn default() -> Settings {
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
            hotkey_convert_selection: "opt+shift+49".into(),
            hotkey_transliterate: "ctrl+opt+17".into(),
            hotkey_toggle_case: "ctrl+opt+8".into(),
            hotkey_pause: "ctrl+opt+35".into(),
            key_delay_us: 0,
            languages: Vec::new(),
            layouts: BTreeMap::new(),
            apps: BTreeMap::new(),
            hint: false,
        }
    }
}
