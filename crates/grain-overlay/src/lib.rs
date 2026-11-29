//! Shared protocol, geometry, and waveform physics for Grain's native Slint
//! dictation overlay.
//!
//! When compiled with `default-features = false` (as a dependency of
//! `src-tauri`), this crate pulls in only `serde` and `serde_json` — never
//! Slint or any GUI libraries.

pub mod protocol;
pub mod wave;
