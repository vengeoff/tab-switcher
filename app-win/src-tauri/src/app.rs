//! Tray, settings window and the Tauri commands. The commands are thin wrappers over
//! `Service` and its `core::session::Session`; every file path comes from a native dialog
//! opened here, never from the page.

use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Mutex, mpsc};
use std::thread;
use tabswitcher_core::io::{Kind, Mode};
use tabswitcher_core::layout::Lang;
use tabswitcher_core::session::lock;
use tabswitcher_core::settings::Settings;
use tabswitcher_win::{Event, Service};
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::window::{Effect, EffectsBuilder};
use tauri::{AppHandle, Emitter, Manager, RunEvent, State, WebviewUrl, WebviewWindow, Wry};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt as _};
use tauri_plugin_dialog::DialogExt;

const TRAY: &str = "main";
const SETTINGS: &str = "settings";
/// Switches shown in the tray menu; kept in memory only.
const RECENT: usize = 5;

const ICON_ACTIVE: &[u8] = include_bytes!("../icons/tray-active.png");
const ICON_PAUSED: &[u8] = include_bytes!("../icons/tray-paused.png");
const ICON_ADMIN: &[u8] = include_bytes!("../icons/tray-admin.png");

type Res<T> = Result<T, String>;

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

struct Core {
    /// The error is shown in the settings window.
    svc: Result<Service, String>,
    ui: Mutex<Ui>,
}

#[derive(Default)]
struct Ui {
    /// "from → to", newest first.
    recent: VecDeque<String>,
    elevated: bool,
}

impl Core {
    fn svc(&self) -> Res<&Service> {
        self.svc.as_ref().map_err(Clone::clone)
    }
}

pub fn run() {
    let builder = tauri::Builder::default()
        // Before anything else: a second copy would add a second hook and convert every word twice.
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            show_settings(app)
        }))
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_dialog::init());
    #[cfg(feature = "updater")]
    let builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    builder
        .invoke_handler(tauri::generate_handler![
            status,
            update,
            set_autostart,
            restart,
            exceptions,
            add_exception,
            remove_exception,
            autoreplace,
            set_autoreplace,
            remove_autoreplace,
            learned,
            forget_learned,
            clear_learned,
            learn_text,
            import,
            export,
            pick_app,
            set_check_updates,
        ])
        .setup(|app| {
            let svc = data_dir()
                .ok_or_else(|| "APPDATA is not set".to_string())
                .and_then(|d| Service::start(d).map_err(text));
            let failed = svc.is_err();
            if let Ok(s) = &svc {
                // The listener runs on the hook thread: hand the event over and return.
                let (tx, rx) = mpsc::channel();
                s.set_listener(Box::new(move |e| {
                    let _ = tx.send(e);
                }));
                let handle = app.handle().clone();
                thread::spawn(move || {
                    for e in rx {
                        on_event(&handle, e);
                    }
                });
            }
            app.manage(Core {
                svc,
                ui: Mutex::default(),
            });
            TrayIconBuilder::with_id(TRAY)
                .icon(Image::from_bytes(ICON_ACTIVE)?)
                .menu(&tray_menu(app.handle())?)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, e| match e.id().as_ref() {
                    "enabled" => {
                        if let Ok(s) = app.state::<Core>().svc() {
                            let _ = s.update(|s| s.enabled = !s.enabled);
                        }
                    }
                    "settings" => show_settings(app),
                    "quit" => app.exit(0),
                    _ => {}
                })
                .on_tray_icon_event(|tray, e| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } = e
                    {
                        show_settings(tray.app_handle());
                    }
                })
                .build(app)?;
            refresh(app.handle());
            if failed {
                show_settings(app.handle());
            }
            #[cfg(feature = "updater")]
            if check_updates() {
                check_update(app.handle().clone());
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("cannot start Tauri")
        .run(|app, e| match e {
            // The settings window closed: the tray stays.
            RunEvent::ExitRequested {
                code: None, api, ..
            } => api.prevent_exit(),
            RunEvent::Exit => {
                if let Ok(s) = app.state::<Core>().svc() {
                    let _ = s.stop();
                }
            }
            _ => {}
        });
}

/// `%APPDATA%\TabSwitcher`: the core's settings and lists.
fn data_dir() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|d| PathBuf::from(d).join("TabSwitcher"))
}

/// Update checks are on unless this file exists. shortcut: a marker file instead of a
/// `Settings` field, because only the Windows build has its own updater (Sparkle keeps the
/// mac switch); move it into `Settings` if the core ever needs it.
fn no_update_check() -> Option<PathBuf> {
    data_dir().map(|d| d.join("no-update-check"))
}

fn check_updates() -> bool {
    no_update_check().is_some_and(|p| !p.exists())
}

fn on_event(app: &AppHandle, e: Event) {
    let core = app.state::<Core>();
    match e {
        Event::Switched { from, to, .. } => {
            let mut ui = lock(&core.ui);
            ui.recent.push_front(format!("{from} → {to}"));
            ui.recent.truncate(RECENT);
        }
        Event::Elevated(on) => lock(&core.ui).elevated = on,
        Event::Layout(_) | Event::Paused(_) => {}
        Event::SwitchFailed | Event::Hint(_) => return,
    }
    refresh(app);
}

/// Brings the tray and an open settings window up to date.
fn refresh(app: &AppHandle) {
    let core = app.state::<Core>();
    let (icon, tip) = match core.svc() {
        Err(_) => (ICON_PAUSED, "Tab Switcher не запущен"),
        Ok(s) if !s.settings().enabled => (ICON_PAUSED, "Tab Switcher: пауза"),
        Ok(_) if lock(&core.ui).elevated => (
            ICON_ADMIN,
            "Tab Switcher: в окне администратора не работает",
        ),
        Ok(_) => (ICON_ACTIVE, "Tab Switcher"),
    };
    if let Some(tray) = app.tray_by_id(TRAY) {
        let _ = Image::from_bytes(icon).map(|i| tray.set_icon(Some(i)));
        let _ = tray.set_tooltip(Some(tip));
        if let Ok(m) = tray_menu(app) {
            let _ = tray.set_menu(Some(m));
        }
    }
    let _ = app.emit_to(SETTINGS, "changed", ());
}

fn tray_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let menu = Menu::new(app)?;
    let none = None::<&str>;
    let core = app.state::<Core>();
    match core.svc() {
        Ok(s) => {
            let layout = s.layout().map_or("—".into(), |l| l.code().to_uppercase());
            menu.append(&MenuItem::new(
                app,
                format!("Раскладка: {layout}"),
                false,
                none,
            )?)?;
            let on = s.settings().enabled;
            menu.append(&CheckMenuItem::with_id(
                app,
                "enabled",
                "Исправлять раскладку",
                true,
                on,
                none,
            )?)?;
            let ui = lock(&core.ui);
            if !ui.recent.is_empty() {
                menu.append(&PredefinedMenuItem::separator(app)?)?;
                for r in &ui.recent {
                    menu.append(&MenuItem::new(app, r, false, none)?)?;
                }
            }
        }
        Err(_) => menu.append(&MenuItem::new(
            app,
            "Не запущен: причина в настройках",
            false,
            none,
        )?)?,
    }
    menu.append(&PredefinedMenuItem::separator(app)?)?;
    menu.append(&MenuItem::with_id(
        app,
        "settings",
        "Настройки…",
        true,
        none,
    )?)?;
    menu.append(&MenuItem::with_id(app, "quit", "Выход", true, none)?)?;
    Ok(menu)
}

/// Created on open and destroyed on close: no WebView2 processes while it is closed.
fn show_settings(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(SETTINGS) {
        let _ = w.unminimize();
        let _ = w.set_focus();
        return;
    }
    let app = app.clone();
    // Building a webview on the event loop thread deadlocks on Windows.
    thread::spawn(move || {
        let _ =
            tauri::WebviewWindowBuilder::new(&app, SETTINGS, WebviewUrl::App("index.html".into()))
                .title("Tab Switcher — настройки")
                .inner_size(880.0, 620.0)
                .min_inner_size(720.0, 480.0)
                .transparent(true)
                .effects(EffectsBuilder::new().effect(Effect::Mica).build())
                .build();
    });
}

#[derive(Serialize)]
struct Status {
    settings: Option<Settings>,
    error: Option<String>,
    warnings: Vec<String>,
    layout: Option<Lang>,
    langs: Vec<&'static str>,
    autostart: bool,
    version: String,
    updater: bool,
    check_updates: bool,
    /// Windows 11: the window has a Mica backdrop, the page keeps its background transparent.
    mica: bool,
}

#[tauri::command]
fn status(app: AppHandle, core: State<'_, Core>) -> Status {
    let svc = core.svc.as_ref().ok();
    Status {
        settings: svc.map(Service::settings),
        error: core.svc.as_ref().err().cloned(),
        warnings: svc.map(|s| s.warnings().to_vec()).unwrap_or_default(),
        layout: svc.and_then(Service::layout),
        langs: Lang::ALL.iter().map(|l| l.code()).collect(),
        autostart: app.autolaunch().is_enabled().unwrap_or(false),
        version: app.package_info().version.to_string(),
        updater: cfg!(feature = "updater"),
        check_updates: check_updates(),
        mica: windows_version::OsVersion::current().build >= 22000,
    }
}

/// Applies the fields of `patch` (part of `Settings` as JSON) inside one settings update, so a
/// Pause hotkey pressed meanwhile is not lost. Refused settings change nothing.
#[tauri::command]
fn update(core: State<'_, Core>, patch: Map<String, Value>) -> Res<Settings> {
    let svc = core.svc()?;
    let mut bad = None;
    svc.update(|s| {
        let Ok(Value::Object(mut v)) = serde_json::to_value(&*s) else {
            return;
        };
        v.extend(patch);
        match serde_json::from_value(Value::Object(v)) {
            Ok(new) => *s = new,
            Err(e) => bad = Some(e.to_string()),
        }
    })
    .map_err(text)?;
    match bad {
        Some(e) => Err(e),
        None => Ok(svc.settings()),
    }
}

#[tauri::command]
fn set_autostart(app: AppHandle, on: bool) -> Res<()> {
    let a = app.autolaunch();
    if on { a.enable() } else { a.disable() }.map_err(text)
}

#[tauri::command]
fn set_check_updates(on: bool) -> Res<()> {
    let p = no_update_check().ok_or("APPDATA is not set")?;
    if on {
        match std::fs::remove_file(&p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(text(e)),
            _ => Ok(()),
        }
    } else {
        std::fs::create_dir_all(p.parent().unwrap_or(&p)).map_err(text)?;
        std::fs::write(&p, b"").map_err(text)
    }
}

/// The active languages are read at start.
#[tauri::command]
fn restart(app: AppHandle, core: State<'_, Core>) {
    if let Ok(s) = core.svc() {
        let _ = s.stop();
    }
    app.restart();
}

#[tauri::command]
fn exceptions(core: State<'_, Core>) -> Res<Vec<String>> {
    Ok(core.svc()?.session().exceptions())
}

#[tauri::command]
fn add_exception(core: State<'_, Core>, word: String) -> Res<()> {
    core.svc()?.session().add_exception(&word).map_err(text)
}

#[tauri::command]
fn remove_exception(core: State<'_, Core>, word: String) -> Res<()> {
    core.svc()?.session().remove_exception(&word).map_err(text)
}

#[tauri::command]
fn autoreplace(core: State<'_, Core>) -> Res<Vec<(String, String)>> {
    Ok(core.svc()?.session().autoreplace())
}

#[tauri::command]
fn set_autoreplace(core: State<'_, Core>, from: String, to: String) -> Res<()> {
    core.svc()?
        .session()
        .set_autoreplace(&from, &to)
        .map_err(text)
}

#[tauri::command]
fn remove_autoreplace(core: State<'_, Core>, from: String) -> Res<()> {
    core.svc()?
        .session()
        .remove_autoreplace(&from)
        .map_err(text)
}

#[tauri::command]
fn learned(core: State<'_, Core>) -> Res<Vec<(String, Lang, u32)>> {
    Ok(core.svc()?.session().learned())
}

#[tauri::command]
fn forget_learned(core: State<'_, Core>, word: String, lang: Lang) -> Res<()> {
    core.svc()?
        .session()
        .forget_learned(&word, lang)
        .map_err(text)
}

#[tauri::command]
fn clear_learned(core: State<'_, Core>) -> Res<()> {
    core.svc()?.session().clear_learned().map_err(text)
}

fn kind(list: &str) -> Res<Kind> {
    match list {
        "exceptions" => Ok(Kind::Exceptions),
        "autoreplace" => Ok(Kind::Autoreplace),
        "learned" => Ok(Kind::Learned),
        _ => Err(format!("unknown list {list}")),
    }
}

/// (file name, filter name, extensions) of a list's file.
fn file(k: Kind) -> (&'static str, &'static str, &'static [&'static str]) {
    match k {
        Kind::Exceptions => ("exceptions.txt", "Текст", &["txt"]),
        Kind::Autoreplace => ("autoreplace.csv", "CSV", &["csv", "txt"]),
        Kind::Learned => ("learned.csv", "CSV", &["csv", "txt"]),
    }
}

/// None: the user cancelled.
fn open(w: &WebviewWindow, filter: &str, ext: &[&str]) -> Option<PathBuf> {
    w.dialog()
        .file()
        .set_parent(w)
        .add_filter(filter, ext)
        .blocking_pick_file()?
        .into_path()
        .ok()
}

// The dialog commands run off the event loop (`async`): a blocking dialog there would hang it.

#[tauri::command(async)]
fn learn_text(w: WebviewWindow, core: State<'_, Core>) -> Res<Option<Value>> {
    let Some(path) = open(&w, "Текст", &["txt"]) else {
        return Ok(None);
    };
    let r = core.svc()?.session().learn_text_file(&path).map_err(text)?;
    Ok(Some(
        json!({ "wordsSeen": r.words_seen, "added": r.added, "skipped": r.skipped }),
    ))
}

#[tauri::command(async)]
fn import(
    w: WebviewWindow,
    core: State<'_, Core>,
    list: String,
    replace: bool,
) -> Res<Option<Value>> {
    let k = kind(&list)?;
    let (_, filter, ext) = file(k);
    let Some(path) = open(&w, filter, ext) else {
        return Ok(None);
    };
    let mode = if replace { Mode::Replace } else { Mode::Merge };
    let r = core
        .svc()?
        .session()
        .import_file(k, &path, mode)
        .map_err(text)?;
    Ok(Some(
        json!({ "added": r.added, "duplicates": r.duplicates, "errors": r.errors }),
    ))
}

/// Returns the saved file's name; None: cancelled.
#[tauri::command(async)]
fn export(w: WebviewWindow, core: State<'_, Core>, list: String) -> Res<Option<String>> {
    let k = kind(&list)?;
    let (name, filter, ext) = file(k);
    let Some(path) = w
        .dialog()
        .file()
        .set_parent(&w)
        .set_file_name(name)
        .add_filter(filter, ext)
        .blocking_save_file()
        .and_then(|p| p.into_path().ok())
    else {
        return Ok(None);
    };
    core.svc()?.session().export_file(k, &path).map_err(text)?;
    Ok(path.file_name().map(|n| n.to_string_lossy().into_owned()))
}

/// An app's id on Windows: the lowercase exe name (see `tabswitcher_win::focus`).
#[tauri::command(async)]
fn pick_app(w: WebviewWindow) -> Option<String> {
    let path = open(&w, "Программы", &["exe"])?;
    Some(path.file_name()?.to_string_lossy().to_lowercase())
}

/// Checks once at start and asks before installing anything.
#[cfg(feature = "updater")]
fn check_update(app: AppHandle) {
    use tauri_plugin_dialog::MessageDialogButtons;
    use tauri_plugin_updater::UpdaterExt;
    tauri::async_runtime::spawn(async move {
        // A failed check stays silent: the next start tries again.
        let Ok(updater) = app.updater() else {
            return;
        };
        let Ok(Some(update)) = updater.check().await else {
            return;
        };
        let a = app.clone();
        app.dialog()
            .message(format!(
                "Доступна версия {}, установлена {}. На время установки Tab Switcher закроется.",
                update.version, update.current_version
            ))
            .title("Обновление Tab Switcher")
            .buttons(MessageDialogButtons::OkCancelCustom(
                "Обновить".into(),
                "Позже".into(),
            ))
            .show(move |ok| {
                if ok {
                    tauri::async_runtime::spawn(install(a, update));
                }
            });
    });
}

#[cfg(feature = "updater")]
async fn install(app: AppHandle, update: tauri_plugin_updater::Update) {
    let bytes = match update.download(|_, _| {}, || {}).await {
        Ok(b) => b,
        Err(e) => {
            app.dialog()
                .message(format!("Не удалось скачать обновление: {e}"))
                .show(|_| {});
            return;
        }
    };
    // The installer ends this process: save first.
    if let Ok(s) = app.state::<Core>().svc() {
        let _ = s.stop();
    }
    if let Err(e) = update.install(bytes) {
        app.dialog()
            .message(format!("Не удалось установить обновление: {e}"))
            .blocking_show();
    }
    // Brings the stopped service back after a failed install.
    app.restart();
}
