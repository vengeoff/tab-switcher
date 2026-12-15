//! UniFFI surface for the Swift app: `Core` wraps `Service` plus the store directory.
//!
//! Everything that touches user lists (CRUD, import, export) needs a running service and
//! throws `CoreError::NotRunning` otherwise. `settings()` / `set_settings()` also work while
//! stopped: they read and write the store directly, so the UI can show and change settings
//! before permissions are granted.

use crate::input_source::{Sources, enabled_layouts};
use crate::permissions;
use crate::service::{Event, Service, ServiceError, lock};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tabswitcher_core::detect::{PairMode, pair_mode};
use tabswitcher_core::io;
use tabswitcher_core::layout::Lang;
use tabswitcher_core::session::{self, Session};
use tabswitcher_core::settings::{AppProfile, Settings};
use tabswitcher_core::store::Store;

#[derive(Debug, PartialEq, Eq, uniffi::Error)]
pub enum CoreError {
    /// The call needs a running service: call `start()` first.
    NotRunning,
    /// `start()` must be called on the main thread.
    NotMainThread,
    /// Fewer than two supported languages have a keyboard layout; `name` is a human-readable message.
    MissingLayout {
        name: String,
    },
    /// The event tap could not be created: Accessibility / Input Monitoring not granted.
    TapFailed,
    Io {
        message: String,
    },
    /// Rejected input (e.g. an exception with spaces).
    Invalid {
        message: String,
    },
}

impl std::fmt::Display for CoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CoreError::NotRunning => f.write_str("the service is not running"),
            CoreError::NotMainThread => f.write_str("start() must be called on the main thread"),
            CoreError::TapFailed => f.write_str("cannot create the event tap: permissions missing"),
            CoreError::MissingLayout { name: m }
            | CoreError::Io { message: m }
            | CoreError::Invalid { message: m } => f.write_str(m),
        }
    }
}

impl std::error::Error for CoreError {}

impl From<ServiceError> for CoreError {
    fn from(e: ServiceError) -> CoreError {
        match e {
            ServiceError::Layout(name) => CoreError::MissingLayout { name },
            ServiceError::Store(e) => e.into(),
            ServiceError::Tap => CoreError::TapFailed,
            ServiceError::NotMainThread => CoreError::NotMainThread,
        }
    }
}

impl From<session::Error> for CoreError {
    fn from(e: session::Error) -> CoreError {
        match e {
            session::Error::Invalid(message) => CoreError::Invalid { message },
            session::Error::Io(message) => CoreError::Io { message },
        }
    }
}

impl From<std::io::Error> for CoreError {
    fn from(e: std::io::Error) -> CoreError {
        CoreError::Io {
            message: e.to_string(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DataKind {
    Exceptions,
    Autoreplace,
    Learned,
}

impl From<DataKind> for io::Kind {
    fn from(k: DataKind) -> io::Kind {
        match k {
            DataKind::Exceptions => io::Kind::Exceptions,
            DataKind::Autoreplace => io::Kind::Autoreplace,
            DataKind::Learned => io::Kind::Learned,
        }
    }
}

/// `Merge` keeps existing entries (same key = duplicate); `Replace` clears the list first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ImportMode {
    Merge,
    Replace,
}

impl From<ImportMode> for io::Mode {
    fn from(m: ImportMode) -> io::Mode {
        match m {
            ImportMode::Merge => io::Mode::Merge,
            ImportMode::Replace => io::Mode::Replace,
        }
    }
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct FfiSettings {
    pub version: u32,
    pub enabled: bool,
    pub auto_switch: bool,
    pub early_switch: bool,
    pub fix_two_capitals: bool,
    pub learning: bool,
    pub sound: bool,
    /// Bundle ids.
    pub excluded_apps: Vec<String>,
    pub hotkey_convert_last: String,
    pub hotkey_convert_selection: String,
    pub hotkey_transliterate: String,
    pub hotkey_toggle_case: String,
    pub hotkey_pause: String,
    pub key_delay_us: u32,
    /// Per-app profiles, by bundle id.
    pub apps: Vec<FfiAppProfile>,
    /// Low-confidence hint in the menu bar.
    pub hint: bool,
}

/// `Settings::apps` entry (Task 27).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct FfiAppProfile {
    /// Bundle id.
    pub app: String,
    /// No automatic switch; the hotkeys still work.
    pub manual_only: bool,
    /// None: the global setting.
    pub early_switch: Option<bool>,
    pub strict: bool,
    /// None: the global setting.
    pub key_delay_us: Option<u32>,
}

impl FfiAppProfile {
    fn new(app: String, p: AppProfile) -> FfiAppProfile {
        let AppProfile {
            manual_only,
            early_switch,
            strict,
            key_delay_us,
        } = p;
        FfiAppProfile {
            app,
            manual_only,
            early_switch,
            strict,
            key_delay_us,
        }
    }
}

/// The profile `app` gets without one of its own: strict for terminals and code editors.
#[uniffi::export]
pub fn default_app_profile(app: String) -> FfiAppProfile {
    let p = Settings::default().profile(&app);
    FfiAppProfile::new(app, p)
}

impl From<Settings> for FfiSettings {
    fn from(s: Settings) -> FfiSettings {
        FfiSettings {
            version: s.version,
            enabled: s.enabled,
            auto_switch: s.auto_switch,
            early_switch: s.early_switch,
            fix_two_capitals: s.fix_two_capitals,
            learning: s.learning,
            sound: s.sound,
            excluded_apps: s.excluded_apps,
            hotkey_convert_last: s.hotkey_convert_last,
            hotkey_convert_selection: s.hotkey_convert_selection,
            hotkey_transliterate: s.hotkey_transliterate,
            hotkey_toggle_case: s.hotkey_toggle_case,
            hotkey_pause: s.hotkey_pause,
            key_delay_us: s.key_delay_us,
            apps: s
                .apps
                .into_iter()
                .map(|(a, p)| FfiAppProfile::new(a, p))
                .collect(),
            hint: s.hint,
        }
    }
}

impl FfiSettings {
    /// Copies the fields the UI edits onto `s`. `version` and the v2 fields the UI does not
    /// carry yet (languages, layouts) are kept.
    /// Destructured without `..`: a new field must be handled here or the build fails.
    fn apply(self, s: &mut Settings) {
        let FfiSettings {
            version: _,
            enabled,
            auto_switch,
            early_switch,
            fix_two_capitals,
            learning,
            sound,
            excluded_apps,
            hotkey_convert_last,
            hotkey_convert_selection,
            hotkey_transliterate,
            hotkey_toggle_case,
            hotkey_pause,
            key_delay_us,
            apps,
            hint,
        } = self;
        s.enabled = enabled;
        s.auto_switch = auto_switch;
        s.early_switch = early_switch;
        s.fix_two_capitals = fix_two_capitals;
        s.learning = learning;
        s.sound = sound;
        s.excluded_apps = excluded_apps;
        s.hotkey_convert_last = hotkey_convert_last;
        s.hotkey_convert_selection = hotkey_convert_selection;
        s.hotkey_transliterate = hotkey_transliterate;
        s.hotkey_toggle_case = hotkey_toggle_case;
        s.hotkey_pause = hotkey_pause;
        s.key_delay_us = key_delay_us;
        s.hint = hint;
        s.apps = apps
            .into_iter()
            .map(|p| {
                let profile = AppProfile {
                    manual_only: p.manual_only,
                    early_switch: p.early_switch,
                    strict: p.strict,
                    key_delay_us: p.key_delay_us,
                };
                (p.app, profile)
            })
            .collect();
    }
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Pair {
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct Learned {
    pub word: String,
    /// ISO 639-1, e.g. `"en"`.
    pub lang_code: String,
    pub count: u32,
}

/// `line` is 1-based; 0 means the row was rejected after parsing (no line known).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ImportError {
    pub line: u64,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct ImportReport {
    pub added: u64,
    pub duplicates: u64,
    pub errors: Vec<ImportError>,
}

impl From<io::Report> for ImportReport {
    fn from(r: io::Report) -> ImportReport {
        ImportReport {
            added: r.added as u64,
            duplicates: r.duplicates as u64,
            errors: r
                .errors
                .into_iter()
                .map(|(line, message)| ImportError {
                    line: line as u64,
                    message,
                })
                .collect(),
        }
    }
}

/// "Learn from my text": word tokens in the file, words learned, distinct words left out.
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LearnReport {
    pub words_seen: u64,
    pub added: u64,
    pub skipped: u64,
}

/// Service events. Called on the event-tap thread (inside the keyboard callback) or on the
/// main thread. Implementations must return immediately and must never block: hop to the
/// main actor asynchronously (`Task { @MainActor in ... }` / `DispatchQueue.main.async`),
/// never `DispatchQueue.main.sync`. Do not call any `Core` method (including `set_listener`,
/// `stop`, list reads) from inside a callback: do it from the hopped-to main-actor task.
#[uniffi::export(with_foreign)]
pub trait CoreListener: Send + Sync {
    /// `lang_code`: ISO 639-1 of the layout now active, e.g. `"en"`.
    fn on_switch(&self, from: String, to: String, lang_code: String);
    fn on_layout(&self, lang_code: String);
    fn on_paused(&self, paused: bool);
    /// Low-confidence hint (setting `hint`): the word just typed may belong in layout
    /// `lang_code`; the convert-last hotkey fixes it.
    fn on_hint(&self, lang_code: String);
}

fn install(s: &Service, l: Arc<dyn CoreListener>) {
    s.set_listener(Box::new(move |e| match e {
        Event::Switched { from, to, lang } => l.on_switch(from, to, lang.code().into()),
        Event::Layout(lang) => l.on_layout(lang.code().into()),
        Event::Paused(p) => l.on_paused(p),
        Event::Hint(lang) => l.on_hint(lang.code().into()),
    }));
}

fn lang(code: &str) -> Result<Lang, CoreError> {
    Lang::from_code(code).ok_or_else(|| CoreError::Invalid {
        message: format!("unknown language {code}"),
    })
}

/// An enabled keyboard layout (`Core::installed_layouts`).
#[derive(Clone, Debug, PartialEq, Eq, uniffi::Record)]
pub struct LayoutInfo {
    /// TIS input source id.
    pub id: String,
    pub name: String,
    pub lang_code: String,
    pub active: bool,
}

/// True when the pair switches on its own, false when only by the hotkey (`PairMode`).
#[uniffi::export]
pub fn pair_auto(a: String, b: String) -> bool {
    match (Lang::from_code(&a), Lang::from_code(&b)) {
        (Some(a), Some(b)) => pair_mode(a, b) == PairMode::Auto,
        _ => false,
    }
}

#[derive(uniffi::Object)]
pub struct Core {
    dir: PathBuf,
    /// Arc so calls can clone it out and release this lock before IO or the user lock.
    service: Mutex<Option<Arc<Service>>>,
    listener: Mutex<Option<Arc<dyn CoreListener>>>,
    warnings: Mutex<Vec<String>>,
}

impl Core {
    /// Runs `f` without holding the `service` lock.
    fn with_service<T>(
        &self,
        f: impl FnOnce(&Service) -> Result<T, CoreError>,
    ) -> Result<T, CoreError> {
        let s = lock(&self.service).clone().ok_or(CoreError::NotRunning)?;
        f(&s)
    }

    fn read<T>(&self, f: impl FnOnce(&Session) -> T) -> Result<T, CoreError> {
        self.with_service(|s| Ok(f(s.session())))
    }

    /// Adds load notes not already listed: a quarantine note appears only on the load that
    /// moved the file, so a later load must not drop it.
    fn add_warnings(&self, new: impl IntoIterator<Item = String>) {
        let mut w = lock(&self.warnings);
        for n in new {
            if !w.contains(&n) {
                w.push(n);
            }
        }
    }

    fn edit(
        &self,
        f: impl FnOnce(&Session) -> Result<(), session::Error>,
    ) -> Result<(), CoreError> {
        self.with_service(|s| Ok(f(s.session())?))
    }

    /// Settings that pick the layouts: saved, then the service restarts to rebuild its key
    /// map. While stopped, writes the store directly, like `set_settings`.
    fn change(&self, f: impl FnOnce(&mut Settings)) -> Result<(), CoreError> {
        let g = lock(&self.service);
        if let Some(s) = g.clone() {
            drop(g);
            s.update(f)?;
            drop(s);
            self.stop()?;
            return self.start();
        }
        let store = Store::new(self.dir.clone());
        let mut d = store.load()?;
        f(&mut d.settings);
        d.settings
            .validate()
            .map_err(|message| CoreError::Invalid { message })?;
        Ok(store.save(&d)?)
    }
}

#[uniffi::export]
impl Core {
    /// Uses `~/Library/Application Support/TABswitcher`. Does not start anything.
    #[uniffi::constructor]
    pub fn new() -> Arc<Core> {
        Arc::new(Core {
            dir: Store::default_dir(),
            service: Mutex::new(None),
            listener: Mutex::new(None),
            warnings: Mutex::new(Vec::new()),
        })
    }

    /// Loads the store and starts the event tap. Call on the main thread with the main run
    /// loop running (normal for an app). No-op if already running.
    pub fn start(&self) -> Result<(), CoreError> {
        let mut g = lock(&self.service);
        if g.is_some() {
            return Ok(());
        }
        let s = Service::start(self.dir.clone())?;
        if let Some(l) = lock(&self.listener).clone() {
            install(&s, l);
        }
        self.add_warnings(s.warnings().iter().cloned());
        *g = Some(Arc::new(s));
        Ok(())
    }

    /// Stops the tap and saves. Call on the main thread. No-op if not running.
    pub fn stop(&self) -> Result<(), CoreError> {
        // Released before joining the tap thread, so a listener calling into Core cannot
        // deadlock. A call still holding a clone keeps the stopped service until it returns;
        // its drop runs the idempotent stop again.
        let s = lock(&self.service).take();
        if let Some(s) = s {
            s.stop()?;
        }
        Ok(())
    }

    pub fn is_running(&self) -> bool {
        lock(&self.service).is_some()
    }

    /// ISO 639-1 of the current input source, if it is an active layout. None while stopped.
    pub fn layout(&self) -> Option<String> {
        lock(&self.service)
            .as_ref()
            .and_then(|s| s.layout())
            .map(|l| l.code().into())
    }

    /// Notes about skipped rows, quarantined files or failed writes from the loads so far, for the UI.
    pub fn warnings(&self) -> Vec<String> {
        lock(&self.warnings).clone()
    }

    /// Enabled keyboard layouts of the supported languages. `active`: used by the running
    /// service, or (stopped) by the next start. Main thread (TIS).
    pub fn installed_layouts(&self) -> Vec<LayoutInfo> {
        let running = lock(&self.service).clone();
        let next = match running {
            Some(_) => None,
            None => {
                let s = Store::new(self.dir.clone()).load().map(|d| d.settings);
                Sources::find(&s.unwrap_or_default()).ok().map(|f| f.0)
            }
        };
        enabled_layouts()
            .into_iter()
            .map(|(id, name, l)| LayoutInfo {
                active: match &running {
                    Some(s) => s.layout_id(l) == Some(id.as_str()),
                    None => next
                        .as_ref()
                        .and_then(|n| n.get(l))
                        .is_some_and(|s| s.id == id),
                },
                id,
                name,
                lang_code: l.code().into(),
            })
            .collect()
    }

    /// Active languages (ISO 639-1; empty = automatic). Restarts a running service.
    pub fn set_languages(&self, codes: Vec<String>) -> Result<(), CoreError> {
        let langs = codes
            .iter()
            .map(|c| lang(c))
            .collect::<Result<Vec<_>, _>>()?;
        self.change(|s| s.languages = langs)
    }

    /// The input source (TIS id) for a language. Restarts a running service.
    pub fn set_layout(&self, lang_code: String, id: String) -> Result<(), CoreError> {
        let l = lang(&lang_code)?;
        self.change(|s| {
            s.layouts.insert(l, id);
        })
    }

    /// While stopped, read from disk (defaults if that fails; the error goes to `warnings()`).
    /// The stopped path keeps the `service` lock so a concurrent `start()` cannot race it.
    pub fn settings(&self) -> FfiSettings {
        let g = lock(&self.service);
        if let Some(s) = g.as_ref() {
            return s.settings().into();
        }
        match Store::new(self.dir.clone()).load() {
            Ok(d) => {
                self.add_warnings(d.warnings);
                d.settings.into()
            }
            Err(e) => {
                self.add_warnings([format!("cannot load settings: {e}")]);
                Settings::default().into()
            }
        }
    }

    /// Applies and saves. While stopped, writes the store directly (holding the `service` lock
    /// so a concurrent `start()` cannot race the write).
    pub fn set_settings(&self, settings: FfiSettings) -> Result<(), CoreError> {
        let g = lock(&self.service);
        if let Some(s) = g.clone() {
            drop(g);
            return Ok(s.update(|cur| settings.apply(cur))?);
        }
        let store = Store::new(self.dir.clone());
        let mut d = store.load()?;
        settings.apply(&mut d.settings);
        Ok(store.save(&d)?)
    }

    pub fn has_accessibility(&self) -> bool {
        permissions::has_accessibility()
    }

    pub fn has_input_monitoring(&self) -> bool {
        permissions::has_input_monitoring()
    }

    /// Shows the system prompts for whatever is not granted yet.
    pub fn request_permissions(&self) {
        permissions::request_accessibility();
        permissions::request_input_monitoring();
    }

    /// Sorted.
    pub fn exceptions(&self) -> Result<Vec<String>, CoreError> {
        self.read(Session::exceptions)
    }

    pub fn add_exception(&self, word: String) -> Result<(), CoreError> {
        self.edit(|s| s.add_exception(&word))
    }

    pub fn remove_exception(&self, word: String) -> Result<(), CoreError> {
        self.edit(|s| s.remove_exception(&word))
    }

    /// Sorted by `from`.
    pub fn autoreplace(&self) -> Result<Vec<Pair>, CoreError> {
        self.read(|s| {
            s.autoreplace()
                .into_iter()
                .map(|(from, to)| Pair { from, to })
                .collect()
        })
    }

    pub fn set_autoreplace(&self, from: String, to: String) -> Result<(), CoreError> {
        self.edit(|s| s.set_autoreplace(&from, &to))
    }

    pub fn remove_autoreplace(&self, from: String) -> Result<(), CoreError> {
        self.edit(|s| s.remove_autoreplace(&from))
    }

    /// Sorted by (word, lang).
    pub fn learned(&self) -> Result<Vec<Learned>, CoreError> {
        self.read(|s| {
            s.learned()
                .into_iter()
                .map(|(word, l, count)| Learned {
                    word,
                    lang_code: l.code().into(),
                    count,
                })
                .collect()
        })
    }

    pub fn forget_learned(&self, word: String, lang_code: String) -> Result<(), CoreError> {
        let lang = Lang::from_code(&lang_code).ok_or_else(|| CoreError::Invalid {
            message: format!("unknown language {lang_code:?}"),
        })?;
        self.edit(|s| s.forget_learned(&word, lang))
    }

    pub fn clear_learned(&self) -> Result<(), CoreError> {
        self.edit(Session::clear_learned)
    }

    /// Imports a UTF-8 TXT (exceptions) or CSV (autoreplace, learned) file and saves.
    /// `Replace` with no valid rows throws `Invalid` and leaves the list untouched. Learned
    /// rows are imported even with learning off (explicit user action); they pass the same
    /// privacy filter as loaded rows. `ImportError.line == 0` marks a row rejected after
    /// parsing (privacy filter or the learned-words cap).
    pub fn import_file(
        &self,
        kind: DataKind,
        path: String,
        mode: ImportMode,
    ) -> Result<ImportReport, CoreError> {
        self.with_service(|s| {
            Ok(s.session()
                .import_file(kind.into(), Path::new(&path), mode.into())?
                .into())
        })
    }

    /// Learns the words of a UTF-8 text file that are missing from the dictionary and occur at
    /// least twice, and saves; the text itself is not kept. Throws `Invalid` with learning off
    /// and for a file that is not plain text (over 8 MiB, not UTF-8, binary, very long lines).
    pub fn learn_text_file(&self, path: String) -> Result<LearnReport, CoreError> {
        self.with_service(|s| {
            let r = s.session().learn_text_file(Path::new(&path))?;
            Ok(LearnReport {
                words_seen: r.words_seen as u64,
                added: r.added as u64,
                skipped: r.skipped as u64,
            })
        })
    }

    /// Writes the canonical form of one list atomically (temp file next to `path`, then rename).
    pub fn export_file(&self, kind: DataKind, path: String) -> Result<(), CoreError> {
        self.with_service(|s| Ok(s.session().export_file(kind.into(), Path::new(&path))?))
    }

    /// Replaces the listener; kept across stop/start. See `CoreListener` for threading rules.
    pub fn set_listener(&self, listener: Arc<dyn CoreListener>) {
        *lock(&self.listener) = Some(listener.clone());
        let s = lock(&self.service).clone();
        if let Some(s) = s {
            install(&s, listener);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_settings_keeps_fields_the_ui_does_not_carry() {
        let dir = std::env::temp_dir().join(format!("tabswitcher-ffi-v2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let v2 = "version = 2\nlanguages = [\"ru\", \"en\"]\nhint = true\n";
        std::fs::write(dir.join("settings.toml"), v2).unwrap();
        let c = Core {
            dir: dir.clone(),
            service: Mutex::new(None),
            listener: Mutex::new(None),
            warnings: Mutex::new(Vec::new()),
        };
        let mut s = c.settings();
        s.sound = true;
        s.version = 7;
        s.apps
            .push(default_app_profile("com.microsoft.VSCode".into()));
        c.set_settings(s).unwrap();
        let d = Store::new(dir.clone()).load().unwrap().settings;
        assert!(d.sound && d.hint && d.version == 2, "{d:?}");
        assert_eq!(d.languages, [Lang::Ru, Lang::En]);
        assert!(d.apps["com.microsoft.VSCode"].strict, "{d:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn quarantine_warning_survives_later_loads() {
        let dir = std::env::temp_dir().join(format!("tabswitcher-ffi-w-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("settings.toml"), "not = = toml").unwrap();
        let c = Core {
            dir: dir.clone(),
            service: Mutex::new(None),
            listener: Mutex::new(None),
            warnings: Mutex::new(Vec::new()),
        };
        // The first load moves the file aside; the second finds nothing wrong.
        c.settings();
        c.settings();
        let w = c.warnings();
        assert_eq!(w.len(), 1, "{w:?}");
        assert!(w[0].starts_with("settings.toml: unreadable"), "{w:?}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn lists_need_a_running_service() {
        let c = Core::new();
        assert!(!c.is_running());
        assert_eq!(c.exceptions(), Err(CoreError::NotRunning));
        assert_eq!(
            c.import_file(DataKind::Learned, "/nonexistent".into(), ImportMode::Merge),
            Err(CoreError::NotRunning)
        );
        assert_eq!(
            c.learn_text_file("/nonexistent".into()),
            Err(CoreError::NotRunning)
        );
        assert_eq!(c.stop(), Ok(()));
    }
}
