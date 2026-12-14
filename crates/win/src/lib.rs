//! Windows integration: keyboard hook, layouts, synthetic input. The pure parts (key codes,
//! input strokes, replay queue) build and test on every OS; the rest is Windows-only.

pub mod inject;
pub mod keycodes;

#[cfg(windows)]
pub mod hook;
#[cfg(windows)]
pub mod layouts;
#[cfg(windows)]
mod service;

#[cfg(windows)]
pub use service::{Event, Listener, Service, ServiceError};
