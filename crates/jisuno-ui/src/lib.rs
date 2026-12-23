//! `jisuno-ui`: theme tokens and the GPUI views for the Jisuno app.
//!
//! The `*_model` modules and [`tokens`] are pure and build everywhere,
//! including Linux CI. The `*_view` modules are GPUI views and build on macOS
//! and Linux (offscreen snapshots run there, see `examples/snapshots.rs`).
//! `hud_window` hosts the HUD in an NSPanel and is macOS-only; `hud_layer`
//! hosts the HUD and popover as layer-shell surfaces on Linux. Each view takes
//! a plain view-model struct and emits typed intents through a callback; the
//! app hosts them, performs the intents and feeds updated models back.

pub mod hud_model;
pub mod popover_model;
pub mod settings_model;
pub mod setup_model;
pub mod speech_model;
pub mod status_model;
pub mod tokens;

#[cfg(any(target_os = "macos", target_os = "linux"))]
pub mod components;
#[cfg(target_os = "linux")]
pub mod hud_layer;
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub mod hud_view;
#[cfg(target_os = "macos")]
pub mod hud_window;
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub mod icons;
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub mod popover_view;
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub mod settings_view;
#[cfg(any(target_os = "macos", target_os = "linux"))]
pub mod setup_view;
