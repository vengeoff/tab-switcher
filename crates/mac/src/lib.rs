#![cfg(target_os = "macos")]
//! macOS integration: event tap, input sources, synthetic input, selection, permissions.

uniffi::setup_scaffolding!();

pub mod ffi;
pub use tabswitcher_core::hotkey;
mod inject;
mod input_source;
pub use input_source::Source;
pub mod permissions;
mod selection;
mod service;
mod tap;

pub use service::{Event, Listener, Service, ServiceError};
