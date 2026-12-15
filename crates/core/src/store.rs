//! Persistent user data: plain TOML/TXT/CSV files, written atomically.

use crate::io;
use crate::layout::Lang;
use crate::settings::{MAX_LANGUAGES, Settings};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const DEFAULT_EXCEPTIONS_EN: &str = include_str!("../../../assets/defaults/exceptions-en.txt");
const DEFAULT_EXCEPTIONS_RU: &str = include_str!("../../../assets/defaults/exceptions-ru.txt");

#[derive(Clone, Debug, PartialEq)]
pub struct Data {
    pub settings: Settings,
    pub exceptions: Vec<String>,
    pub autoreplace: Vec<(String, String)>,
    pub learned: Vec<(String, Lang, u32)>,
    /// (app bundle id, language, accepted words)
    pub app_prior: Vec<(String, Lang, u32)>,
    /// Adaptive thresholds per layout pair (from, to).
    pub stats: Vec<(Lang, Lang, io::PairStats)>,
    /// Human-readable notes about skipped rows or failed first-run writes, for the UI.
    pub warnings: Vec<String>,
}

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> Store {
        Store { dir }
    }

    /// macOS: `~/Library/Application Support/TABswitcher`; Windows: `%APPDATA%\TabSwitcher`.
    pub fn default_dir() -> PathBuf {
        #[cfg(windows)]
        let (var, sub) = ("APPDATA", "TabSwitcher");
        #[cfg(not(windows))]
        let (var, sub) = ("HOME", "Library/Application Support/TABswitcher");
        std::env::var_os(var)
            .map(PathBuf::from)
            .unwrap_or_default()
            .join(sub)
    }

    /// Missing dir/files give defaults. A file that cannot be parsed as a whole is moved to
    /// `<name>.corrupt-<unix ts>` and defaults are used. Bad CSV/TXT rows are skipped.
    pub fn load(&self) -> std::io::Result<Data> {
        let mut warnings = Vec::new();
        let mut settings = match self.read("settings.toml", &mut warnings)? {
            Some(t) => toml::from_str(&t).unwrap_or_else(|_| {
                self.quarantine("settings.toml", &mut warnings);
                Settings::default()
            }),
            None => Settings::default(),
        };
        // v1 files say `version = 1`; in memory they are the current version (save writes it too).
        settings.version = settings.version.max(Settings::VERSION);
        if settings.languages.len() > MAX_LANGUAGES {
            settings.languages.truncate(MAX_LANGUAGES);
            warnings.push(format!(
                "settings.toml: more than {MAX_LANGUAGES} languages, the first {MAX_LANGUAGES} kept"
            ));
        }
        if settings.languages.len() == 1 {
            settings.languages.clear();
            warnings.push("settings.toml: one language is not a set, automatic choice used".into());
        }
        let exceptions = match self.read("exceptions.txt", &mut warnings)? {
            Some(t) => self.checked("exceptions.txt", &t, io::read_words, &mut warnings),
            None => {
                let merged = format!("{DEFAULT_EXCEPTIONS_EN}\n{DEFAULT_EXCEPTIONS_RU}");
                let mut words = io::read_words(&merged).0;
                words.sort_unstable();
                if let Err(e) = self.write("exceptions.txt", &io::write_words(&words)) {
                    warnings.push(format!("exceptions.txt: could not write defaults: {e}"));
                }
                words
            }
        };
        let autoreplace = self.rows("autoreplace.csv", io::read_pairs, &mut warnings)?;
        let learned = self.rows("learned.csv", io::read_learned, &mut warnings)?;
        let app_prior = self.rows("app_prior.csv", io::read_app_prior, &mut warnings)?;
        let stats = self.rows("stats.csv", io::read_stats, &mut warnings)?;
        Ok(Data {
            settings,
            exceptions,
            autoreplace,
            learned,
            app_prior,
            stats,
            warnings,
        })
    }

    fn rows<T>(
        &self,
        name: &str,
        parse: fn(&str) -> (Vec<T>, io::Report),
        warnings: &mut Vec<String>,
    ) -> std::io::Result<Vec<T>> {
        Ok(match self.read(name, warnings)? {
            Some(t) => self.checked(name, &t, parse, warnings),
            None => Vec::new(),
        })
    }

    /// Parses `text`; if rows were skipped, backs up the original file and records a warning.
    fn checked<T>(
        &self,
        name: &str,
        text: &str,
        parse: fn(&str) -> (Vec<T>, io::Report),
        warnings: &mut Vec<String>,
    ) -> Vec<T> {
        let (items, report) = parse(text);
        if let Some((line, msg)) = report.errors.first() {
            let backup = self.backup(name);
            warnings.push(format!(
                "{name}: skipped {} invalid row(s), first at line {line}: {msg}{}",
                report.errors.len(),
                backup.map_or(String::new(), |b| format!(" (original saved as {b})")),
            ));
        }
        items
    }

    /// Copies the file to `<name>.bak-<unix ts>[-n]`, never overwriting. Returns the backup name;
    /// if the newest existing backup already holds the same bytes, that one.
    fn backup(&self, name: &str) -> Option<String> {
        let prefix = format!("{name}.bak-");
        let newest = fs::read_dir(&self.dir)
            .into_iter()
            .flatten()
            .filter_map(|e| {
                let f = e.ok()?.file_name().into_string().ok()?;
                let rest = f.strip_prefix(&prefix)?;
                let (ts, n) = rest.split_once('-').unwrap_or((rest, "0"));
                Some(((ts.parse::<u64>().ok()?, n.parse::<u32>().ok()?), f))
            })
            .max();
        if let Some((_, f)) = newest
            && fs::read(self.dir.join(&f)).ok() == Some(fs::read(self.dir.join(name)).ok()?)
        {
            return Some(f);
        }
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        for n in 0..1000 {
            let sfx = if n == 0 {
                String::new()
            } else {
                format!("-{n}")
            };
            let b = format!("{name}.bak-{ts}{sfx}");
            let dst = self.dir.join(&b);
            if !dst.exists() {
                return fs::copy(self.dir.join(name), dst).ok().map(|_| b);
            }
        }
        None
    }

    /// Each file is written atomically (temp file in the same dir, then rename).
    pub fn save(&self, d: &Data) -> std::io::Result<()> {
        // Always this build's version, even over a file from a newer build: only the fields this
        // build knows are written, so the newer build must not trust its own fields to be there.
        let settings = Settings {
            version: Settings::VERSION,
            ..d.settings.clone()
        };
        let settings = toml::to_string_pretty(&settings).map_err(std::io::Error::other)?;
        self.write("settings.toml", &settings)?;
        self.write("exceptions.txt", &io::write_words(&d.exceptions))?;
        self.write("autoreplace.csv", &io::write_pairs(&d.autoreplace))?;
        self.write("learned.csv", &io::write_learned(&d.learned))?;
        self.write("app_prior.csv", &io::write_app_prior(&d.app_prior))?;
        self.write("stats.csv", &io::write_stats(&d.stats))
    }

    /// None if the file is missing; invalid UTF-8 quarantines the file and gives None.
    fn read(&self, name: &str, warnings: &mut Vec<String>) -> std::io::Result<Option<String>> {
        match fs::read_to_string(self.dir.join(name)) {
            Ok(t) => Ok(Some(t)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) if e.kind() == std::io::ErrorKind::InvalidData => {
                self.quarantine(name, warnings);
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    fn quarantine(&self, name: &str, warnings: &mut Vec<String>) {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let q = format!("{name}.corrupt-{ts}");
        // Best effort: if the rename fails the next save overwrites the bad file anyway.
        warnings.push(match fs::rename(self.dir.join(name), self.dir.join(&q)) {
            Ok(()) => format!("{name}: unreadable, moved to {q}; defaults used"),
            Err(e) => format!("{name}: unreadable, defaults used (could not move it aside: {e})"),
        });
    }

    fn write(&self, name: &str, text: &str) -> std::io::Result<()> {
        write_atomic(&self.dir, name, text)
    }
}

/// Writes `dir/name` via a temp file in `dir` and a rename.
pub fn write_atomic(dir: &Path, name: &str, text: &str) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!("{name}.tmp-{}", std::process::id()));
    let res = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
        fs::rename(&tmp, dir.join(name))
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    fn tmp() -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!("tabswitcher-test-{}-{n}", std::process::id()))
    }

    fn s(x: &str) -> String {
        x.to_string()
    }

    #[test]
    fn first_run_seeds_exceptions() {
        let dir = tmp();
        let st = Store::new(dir.clone());
        let d = st.load().unwrap();
        assert_eq!(d.settings, Settings::default());
        assert!(d.exceptions.contains(&s("ssh")));
        assert!(d.exceptions.windows(2).all(|w| w[0] < w[1]));
        assert!(dir.join("exceptions.txt").exists());
        assert!(d.autoreplace.is_empty() && d.learned.is_empty() && d.app_prior.is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn roundtrip_and_empty_exceptions_respected() {
        let dir = tmp();
        let st = Store::new(dir.clone());
        let d = Data {
            settings: Settings {
                sound: true,
                ..Settings::default()
            },
            exceptions: vec![],
            autoreplace: vec![(s("a"), s("b"))],
            learned: vec![(s("hello"), Lang::En, 2)],
            app_prior: vec![(s("com.x"), Lang::En, 1), (s("com.x"), Lang::Ru, 2)],
            stats: vec![(
                Lang::Ru,
                Lang::En,
                io::PairStats {
                    switches: 60,
                    undos: 2,
                    manual: 0,
                    shift: 0.05,
                },
            )],
            warnings: vec![],
        };
        st.save(&d).unwrap();
        assert_eq!(st.load().unwrap(), d);
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert!(
            names.iter().all(|n| !n.to_string_lossy().contains("tmp")),
            "{names:?}"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn settings_unknown_and_missing_keys() {
        let dir = tmp();
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("settings.toml"), "sound = true\nfuture_key = 1\n").unwrap();
        let d = Store::new(dir.clone()).load().unwrap();
        assert!(d.settings.sound && d.settings.enabled);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn corrupt_files_are_renamed_and_defaults_used() {
        let dir = tmp();
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("settings.toml"), "this is = = not toml").unwrap();
        fs::write(dir.join("learned.csv"), [0xff, 0xfe, 0x00]).unwrap();
        fs::write(dir.join("exceptions.txt"), "ok\n").unwrap();
        let d = Store::new(dir.clone()).load().unwrap();
        assert_eq!(d.settings, Settings::default());
        assert!(d.learned.is_empty());
        assert_eq!(d.exceptions, vec![s("ok")]);
        let names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into())
            .collect();
        assert!(
            names
                .iter()
                .any(|n| n.starts_with("settings.toml.corrupt-")),
            "{names:?}"
        );
        assert!(
            names.iter().any(|n| n.starts_with("learned.csv.corrupt-")),
            "{names:?}"
        );
        assert!(!dir.join("settings.toml").exists());
        assert_eq!(d.warnings.len(), 2, "{:?}", d.warnings);
        for f in ["settings.toml", "learned.csv"] {
            assert!(
                d.warnings
                    .iter()
                    .any(|w| w.starts_with(&format!("{f}: unreadable, moved to {f}.corrupt-"))),
                "{:?}",
                d.warnings
            );
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn skipped_rows_are_backed_up_and_warned() {
        let dir = tmp();
        fs::create_dir_all(&dir).unwrap();
        let orig = "word,lang,count\nok,en,1\nbad,xx,1\n";
        fs::write(dir.join("learned.csv"), orig).unwrap();
        fs::write(dir.join("exceptions.txt"), "fine\nbad word\n").unwrap();
        let d = Store::new(dir.clone()).load().unwrap();
        assert_eq!(d.warnings.len(), 2, "{:?}", d.warnings);
        assert!(
            d.warnings
                .iter()
                .any(|w| w.starts_with("learned.csv: skipped 1") && w.contains("line 3"))
        );
        let bak = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p.to_string_lossy().contains("learned.csv.bak-"))
            .expect("backup");
        assert_eq!(fs::read_to_string(bak).unwrap(), orig);
        let baks = || {
            fs::read_dir(&dir)
                .unwrap()
                .filter(|e| {
                    e.as_ref()
                        .unwrap()
                        .file_name()
                        .to_string_lossy()
                        .starts_with("learned.csv.bak-")
                })
                .count()
        };
        // Same bytes again: the existing backup is reused.
        Store::new(dir.clone()).load().unwrap();
        assert_eq!(baks(), 1);
        // Changed file: a new backup, the first one is not overwritten.
        fs::write(
            dir.join("learned.csv"),
            "word,lang,count
bad,yy,1
",
        )
        .unwrap();
        Store::new(dir.clone()).load().unwrap();
        assert_eq!(baks(), 2);
        Store::new(dir.clone()).load().unwrap();
        assert_eq!(baks(), 2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn failed_seed_write_keeps_defaults_and_warns() {
        let dir = tmp();
        use std::os::unix::fs::PermissionsExt;
        fs::create_dir_all(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o555)).unwrap();
        let d = Store::new(dir.clone()).load().unwrap();
        assert!(d.exceptions.contains(&s("ssh")));
        assert!(d.warnings.iter().any(|w| w.starts_with("exceptions.txt")));
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bad_csv_rows_are_skipped_not_fatal() {
        let dir = tmp();
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("learned.csv"),
            "word,lang,count\nok,en,1\nbad,xx,1\n",
        )
        .unwrap();
        let d = Store::new(dir.clone()).load().unwrap();
        assert_eq!(d.learned, vec![(s("ok"), Lang::En, 1)]);
        assert!(
            fs::read_dir(&dir).unwrap().all(|e| !e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains("corrupt"))
        );
        fs::remove_dir_all(dir).unwrap();
    }

    /// Wave-1 `settings.toml`, written by the v1 `Settings` struct.
    const SETTINGS_V1: &str = include_str!("../tests/data/settings-v1.toml");

    #[test]
    fn v1_store_migrates_to_v2_without_losing_values() {
        let dir = tmp();
        fs::create_dir_all(&dir).unwrap();
        let learned = "word,lang,count\nghbdtn,en,4\nпривет,ru,2\n";
        fs::write(dir.join("settings.toml"), SETTINGS_V1).unwrap();
        fs::write(dir.join("learned.csv"), learned).unwrap();
        fs::write(
            dir.join("app_prior.csv"),
            "app,en,ru\ncom.a,3,0\ncom.b,1,2\n",
        )
        .unwrap();
        let st = Store::new(dir.clone());
        let d = st.load().unwrap();
        assert!(d.warnings.is_empty(), "{:?}", d.warnings);
        let want = Settings {
            early_switch: false,
            sound: true,
            excluded_apps: vec![s("com.apple.Terminal"), s("com.googlecode.iterm2")],
            hotkey_convert_selection: s("opt+shift+49"),
            hotkey_transliterate: s("ctrl+opt+17"),
            hotkey_toggle_case: s("ctrl+opt+8"),
            hotkey_pause: s("ctrl+opt+shift+35"),
            key_delay_us: 300,
            ..Settings::default()
        };
        assert_eq!(d.settings, want);
        assert_eq!(d.settings.version, 2);
        st.save(&d).unwrap();
        let toml = fs::read_to_string(dir.join("settings.toml")).unwrap();
        assert!(toml.starts_with("version = 2\n"), "{toml}");
        assert_eq!(
            fs::read_to_string(dir.join("learned.csv")).unwrap(),
            learned
        );
        assert_eq!(
            fs::read_to_string(dir.join("app_prior.csv")).unwrap(),
            "app,lang,count\ncom.a,en,3\ncom.a,ru,0\ncom.b,en,1\ncom.b,ru,2\n"
        );
        assert_eq!(st.load().unwrap(), d);

        // Downgrade: the v1 struct (a copy) reads the v2 file and keeps its own fields.
        #[derive(serde::Deserialize, Default, Debug, PartialEq)]
        #[serde(default)]
        struct SettingsV1 {
            version: u32,
            enabled: bool,
            auto_switch: bool,
            early_switch: bool,
            fix_two_capitals: bool,
            learning: bool,
            sound: bool,
            excluded_apps: Vec<String>,
            hotkey_convert_last: String,
            hotkey_convert_selection: String,
            hotkey_transliterate: String,
            hotkey_toggle_case: String,
            hotkey_pause: String,
            key_delay_us: u32,
        }
        let v1: SettingsV1 = toml::from_str(SETTINGS_V1).unwrap();
        let mut v2 = d.settings.clone();
        v2.languages = vec![Lang::Ru, Lang::En];
        v2.layouts
            .insert(Lang::Ru, s("com.apple.keylayout.Russian"));
        v2.apps.insert(
            s("com.apple.Terminal"),
            crate::settings::AppProfile {
                manual_only: true,
                key_delay_us: Some(500),
                ..Default::default()
            },
        );
        v2.hint = true;
        st.save(&Data {
            settings: v2.clone(),
            ..d.clone()
        })
        .unwrap();
        let text = fs::read_to_string(dir.join("settings.toml")).unwrap();
        let old: SettingsV1 = toml::from_str(&text).unwrap();
        assert_eq!(old, SettingsV1 { version: 2, ..v1 });
        assert_eq!(st.load().unwrap().settings, v2);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn settings_from_a_newer_build_load_without_quarantine() {
        let dir = tmp();
        fs::create_dir_all(&dir).unwrap();
        let text = "version = 3\nsound = true\nfuture_key = 1\nlanguages = [\"en\", \"zz\", \"ru\"]\n\
                    [layouts]\nzz = \"x\"\nru = \"com.apple.keylayout.Russian\"\n\
                    [apps.\"com.x\"]\nstrict = true\nfuture = \"y\"\n[future_table]\na = 1\n";
        fs::write(dir.join("settings.toml"), text).unwrap();
        let d = Store::new(dir.clone()).load().unwrap();
        assert!(d.warnings.is_empty(), "{:?}", d.warnings);
        let st = &d.settings;
        assert!(st.sound && st.version == 3);
        assert_eq!(st.languages, [Lang::En, Lang::Ru]);
        assert_eq!(st.layouts.len(), 1);
        assert!(st.apps["com.x"].strict);
        // Saved by this build: its own version, since the newer fields are gone.
        Store::new(dir.clone()).save(&d).unwrap();
        let saved = fs::read_to_string(dir.join("settings.toml")).unwrap();
        assert!(
            saved.starts_with(&format!("version = {}\n", Settings::VERSION)),
            "{saved}"
        );
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn more_than_four_languages_are_cut_with_a_warning() {
        let dir = tmp();
        fs::create_dir_all(&dir).unwrap();
        let five = "languages = [\"en\", \"ru\", \"uk\", \"de\", \"pl\"]\n";
        fs::write(dir.join("settings.toml"), five).unwrap();
        let d = Store::new(dir.clone()).load().unwrap();
        assert_eq!(d.settings.languages.len(), 4);
        assert!(d.settings.validate().is_ok());
        assert!(
            d.warnings[0].starts_with("settings.toml: more than 4"),
            "{:?}",
            d.warnings
        );
        fs::write(dir.join("settings.toml"), "languages = [\"ru\", \"ru\"]\n").unwrap();
        let d = Store::new(dir.clone()).load().unwrap();
        assert!(d.settings.languages.is_empty() && d.settings.validate().is_ok());
        fs::remove_dir_all(dir).unwrap();
    }
}
