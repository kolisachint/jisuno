//! Platform glue for Jisuno: event tap, text insertion, app identity,
//! permissions. macOS is the full backend; Linux (Hyprland on Wayland) has
//! its own backends behind `#[cfg(target_os = "linux")]`.
//!
//! The crate compiles on every OS (CI included). Everything that needs macOS
//! frameworks lives behind `#[cfg(target_os = "macos")]`; Linux-only code
//! lives behind `#[cfg(target_os = "linux")]`. On other OSes the same public
//! API exists but the failable functions return
//! `Err(anyhow!("jisuno-platform: macOS only"))`.
//!
//! Pure helpers (flag-bit decoding, chord translation, UTF-16 chunking, the
//! settings-pane URLs, hyprctl JSON parsing) are framework-free and
//! unit-tested on all OSes.

pub mod caret;
pub mod frontmost;
pub mod hud_placement;
pub mod insert;
pub mod keys;
pub mod login_item;
pub mod permissions;
pub mod program;
pub mod secure_input;
pub mod status_item;

/// Hyprland queries and the timed process helper used by the Linux backends.
#[cfg(any(target_os = "linux", test))]
pub mod hyprctl;

/// Linux status surface: `status.json` and the waybar signal.
#[cfg(target_os = "linux")]
pub mod linux_status;

/// Omarchy's dictation switch and bar plugin commands.
#[cfg(target_os = "linux")]
pub mod omarchy;
