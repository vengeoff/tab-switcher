//! Windows integration: keyboard hook, layouts, synthetic input. The pure parts (key codes)
//! build and test on every OS; the rest is Windows-only.

pub mod keycodes;

#[cfg(windows)]
pub mod hook;
#[cfg(windows)]
pub mod layouts;
