//! Tab Switcher for Windows: the tray icon and the settings window around
//! `tabswitcher_win::Service`.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod app;

#[cfg(windows)]
fn main() {
    app::run();
}

// A workspace member, so `cargo clippy --workspace` reaches it on macOS too: there it is empty.
#[cfg(not(windows))]
fn main() {}
