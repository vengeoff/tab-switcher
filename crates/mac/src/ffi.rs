//! UniFFI surface for the Swift app: `Core` wraps `Service` plus the store directory.
//!
//! Everything that touches user lists (CRUD, import, export) needs a running service and
//! throws `CoreError::NotRunning` otherwise. `settings()` / `set_settings()` also work while
//! stopped: they read and write the store directly, so the UI can show and change settings
//! before permissions are granted.

use crate::permissions;
use crate::service::{Event, Service, ServiceError, lock};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tabswitcher_core::io;
use tabswitcher_core::layout::Lang;
use tabswitcher_core::learn::{UserData, parse_import};
use tabswitcher_core::settings::Settings;
use tabswitcher_core::store::{Store, write_atomic};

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
        }
    }
}

impl From<FfiSettings> for Settings {
    fn from(s: FfiSettings) -> Settings {
        Settings {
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
        }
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
}

fn install(s: &Service, l: Arc<dyn CoreListener>) {
    s.set_listener(Box::new(move |e| match e {
        Event::Switched { from, to, lang } => l.on_switch(from, to, lang.code().into()),
        Event::Layout(lang) => l.on_layout(lang.code().into()),
        Event::Paused(p) => l.on_paused(p),
    }));
}

/// Reads and parses a UTF-8 file, then merges it into `user`. Reading and parsing happen
/// before taking the lock: the event tap waits on it. A `Replace` with no valid rows is
/// refused (`Invalid`) and changes nothing.
fn import_path(
    user: &Mutex<UserData>,
    kind: DataKind,
    path: &str,
    mode: ImportMode,
) -> Result<ImportReport, CoreError> {
    let text = std::fs::read_to_string(path).map_err(|e| CoreError::Io {
        message: format!("{path}: {e}"),
    })?;
    let (parsed, mut r) = parse_import(kind.into(), &text);
    lock(user)
        .apply(parsed, mode.into(), &mut r)
        .map_err(|e| CoreError::Invalid {
            message: format!("{path}: {e}"),
        })?;
    Ok(r.into())
}

/// Writes the canonical form of one list atomically (temp file next to `path`, then rename).
fn export_path(user: &Mutex<UserData>, kind: DataKind, path: &str) -> Result<(), CoreError> {
    let p = Path::new(path);
    let (Some(dir), Some(name)) = (p.parent(), p.file_name().and_then(|n| n.to_str())) else {
        return Err(CoreError::Invalid {
            message: format!("{path}: not a file path"),
        });
    };
    let text = lock(user).export(kind.into());
    write_atomic(dir, name, &text).map_err(|e| CoreError::Io {
        message: format!("{path}: {e}"),
    })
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

    fn read<T>(&self, f: impl FnOnce(&UserData) -> T) -> Result<T, CoreError> {
        self.with_service(|s| Ok(f(&lock(&s.user()))))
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

    /// Applies `f` to the live user data and saves right away.
    fn edit(&self, f: impl FnOnce(&mut UserData) -> Result<(), String>) -> Result<(), CoreError> {
        self.with_service(|s| {
            f(&mut lock(&s.user())).map_err(|message| CoreError::Invalid { message })?;
            Ok(s.save_now()?)
        })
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
            return Ok(s.set_settings(settings.into())?);
        }
        let store = Store::new(self.dir.clone());
        let mut d = store.load()?;
        d.settings = settings.into();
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
        self.read(UserData::exceptions)
    }

    pub fn add_exception(&self, word: String) -> Result<(), CoreError> {
        self.edit(|u| u.add_exception(&word))
    }

    pub fn remove_exception(&self, word: String) -> Result<(), CoreError> {
        self.edit(|u| {
            u.remove_exception(&word);
            Ok(())
        })
    }

    /// Sorted by `from`.
    pub fn autoreplace(&self) -> Result<Vec<Pair>, CoreError> {
        self.read(|u| {
            u.autoreplace_pairs()
                .into_iter()
                .map(|(from, to)| Pair { from, to })
                .collect()
        })
    }

    pub fn set_autoreplace(&self, from: String, to: String) -> Result<(), CoreError> {
        self.edit(|u| u.set_autoreplace(&from, &to))
    }

    pub fn remove_autoreplace(&self, from: String) -> Result<(), CoreError> {
        self.edit(|u| {
            u.remove_autoreplace(&from);
            Ok(())
        })
    }

    /// Sorted by (word, lang).
    pub fn learned(&self) -> Result<Vec<Learned>, CoreError> {
        self.read(|u| {
            u.learned_rows()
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
        self.edit(|u| {
            u.forget_learned(&word, lang);
            Ok(())
        })
    }

    pub fn clear_learned(&self) -> Result<(), CoreError> {
        self.edit(|u| {
            u.clear_learned();
            Ok(())
        })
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
            let r = import_path(&s.user(), kind, &path, mode)?;
            s.save_now()?;
            Ok(r)
        })
    }

    pub fn export_file(&self, kind: DataKind, path: String) -> Result<(), CoreError> {
        self.with_service(|s| export_path(&s.user(), kind, &path))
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
    use tabswitcher_core::store::Data;

    fn user() -> Mutex<UserData> {
        Mutex::new(UserData::from_data(&Data {
            settings: Settings::default(),
            exceptions: vec![],
            autoreplace: vec![],
            learned: vec![],
            app_prior: vec![],
            warnings: vec![],
        }))
    }

    #[test]
    fn import_export_roundtrip_through_files() {
        let dir = std::env::temp_dir().join(format!("tabswitcher-ffi-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = |n: &str| dir.join(n).to_string_lossy().into_owned();
        let inputs = [
            (DataKind::Exceptions, "ssh\ngit\nbad word\n", 1),
            (
                DataKind::Autoreplace,
                "from,to\nbtw,\"by the way, ok\"\n",
                0,
            ),
            (
                DataKind::Learned,
                "word,lang,count\nkek,en,3\nпривет,ru,2\n",
                0,
            ),
        ];
        let u = user();
        for (kind, text, errors) in inputs {
            std::fs::write(p("in"), text).unwrap();
            let r = import_path(&u, kind, &p("in"), ImportMode::Merge).unwrap();
            assert_eq!(r.errors.len(), errors, "{kind:?}: {r:?}");
            export_path(&u, kind, &p("out")).unwrap();
            let v = user();
            let r = import_path(&v, kind, &p("out"), ImportMode::Replace).unwrap();
            assert!(r.errors.is_empty(), "{kind:?}: {r:?}");
            export_path(&v, kind, &p("again")).unwrap();
            let out = std::fs::read_to_string(p("out")).unwrap();
            assert_eq!(std::fs::read_to_string(p("again")).unwrap(), out);
            assert!(!out.is_empty() && r.added > 0, "{kind:?}");
        }
        assert_eq!(lock(&u).exceptions(), vec!["git".to_string(), "ssh".into()]);

        // Replace with an empty or wrong-kind file is refused and wipes nothing.
        for text in ["", "from,to\nbtw,by the way\nomg,wow\n"] {
            std::fs::write(p("in"), text).unwrap();
            let e = import_path(&u, DataKind::Exceptions, &p("in"), ImportMode::Replace);
            assert!(matches!(e, Err(CoreError::Invalid { .. })), "{e:?}");
        }
        assert_eq!(lock(&u).exceptions(), vec!["git".to_string(), "ssh".into()]);

        std::fs::write(p("bin"), [0xff, 0xfe, 0x00]).unwrap();
        let e = import_path(&u, DataKind::Exceptions, &p("bin"), ImportMode::Merge).unwrap_err();
        assert!(matches!(e, CoreError::Io { .. }), "{e:?}");
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().all(|n| !n.contains(".tmp-")), "{names:?}");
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
        assert_eq!(c.stop(), Ok(()));
    }
}
