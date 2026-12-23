//! jisuno entry point. The CLI and its subcommands live in [`cli`]; the
//! dictation app (macOS and Linux, `app` feature) lives in `app`.

#[cfg(all(feature = "app", any(target_os = "macos", target_os = "linux")))]
mod app;
mod cli;
#[cfg(target_os = "linux")]
#[cfg_attr(not(feature = "app"), allow(dead_code))]
mod hyprland_setup;
// The CLI uses the client half; the server half (parsing requests, building
// responses) is the app's.
#[cfg_attr(not(feature = "app"), allow(dead_code))]
mod ipc;
#[cfg(any(target_os = "linux", feature = "app"))]
#[cfg_attr(not(feature = "app"), allow(dead_code))]
mod saved_state;
mod serve;
#[cfg(feature = "app")]
mod watch;

fn main() {
    cli::run();
}
