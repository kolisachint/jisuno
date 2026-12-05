//! Offscreen snapshots: renders every view state to a PNG, with no display.
//!
//! The HUD states (the `hud_gallery` samples) sit on a mid-grey two-colour
//! gradient so the island edges show. Settings panes, the popover and the
//! Welcome window render on their Quiet ground in both palettes, the same
//! fixtures `windows_gallery` uses. The HUD island is always dark (§1.1), so
//! it has one image, not one per palette.
//!
//! Needs the `snapshots` feature (GPUI's headless test platform) and, on
//! Linux, a Vulkan ICD for the software renderer (lavapipe):
//!
//! ```sh
//! cargo run -p jisuno-ui --example snapshots --features snapshots -- target/snapshots
//! ```
//!
//! The directory is argv[1] (default `target/snapshots`). Filenames:
//! `hud-NN-<state>.png`, `popover-<sample>-<palette>.png`,
//! `settings-<pane>-<palette>.png`, `welcome-<sample>-<palette>.png`.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use anyhow::Result;
use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, rgb, size, AnyWindowHandle, App,
    Context, Div, Entity, HeadlessAppContext, Render, Window,
};
use jisuno_logic::keybindings::{self, Platform};
use jisuno_ui::hud_model::{all_samples, KeyLabels};
use jisuno_ui::hud_view::{hud_island, load_system_fonts};
use jisuno_ui::popover_model::PopoverModel;
use jisuno_ui::popover_view::{popover_view, PopoverEmit};
use jisuno_ui::settings_model::{ModelId, Pane, SettingsModel};
use jisuno_ui::settings_view::{settings_view, SettingsEmit};
use jisuno_ui::tokens::{
    Theme, HUD_WINDOW_H, HUD_WINDOW_W, POPOVER_W, SETTINGS_WINDOW_H, SETTINGS_WINDOW_W, WELCOME_W,
};
use jisuno_ui::welcome_model::WelcomeModel;
use jisuno_ui::welcome_view::{welcome_view, WelcomeEmit};

/// The HUD window size, as `hud_window::HUD_WINDOW_SIZE` (that module is
/// macOS-only, so the tokens are used directly).
const HUD_SIZE: (f32, f32) = (HUD_WINDOW_W, HUD_WINDOW_H);
const POPOVER_SIZE: (f32, f32) = (POPOVER_W + 40.0, 600.0);
const SETTINGS_SIZE: (f32, f32) = (SETTINGS_WINDOW_W, SETTINGS_WINDOW_H);

/// A render root that calls a draw closure each frame.
struct Scene(Box<dyn Fn() -> Div>);

impl Scene {
    fn new(draw: impl Fn() -> Div + 'static) -> Self {
        Self(Box::new(draw))
    }
}

impl Render for Scene {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        (self.0)()
    }
}

/// Mid-grey desktop stand-in behind a HUD island.
fn desktop(child: Div) -> Div {
    div()
        .size_full()
        .bg(linear_gradient(
            135.0,
            linear_color_stop(rgb(0x4b5260), 0.0),
            linear_color_stop(rgb(0xa9aeb8), 1.0),
        ))
        .flex()
        .flex_col()
        .items_center()
        .child(child)
}

/// A window ground in the palette colour, the view centred on it.
fn ground(color: u32, child: Div) -> Div {
    div()
        .size_full()
        .bg(rgb(color))
        .flex()
        .items_center()
        .justify_center()
        .child(child)
}

fn palettes() -> [(&'static str, Theme); 2] {
    [
        ("light", Theme::quiet_light()),
        ("dark", Theme::quiet_dark()),
    ]
}

/// Lowercase, runs of non-alphanumerics become one `-`.
fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// `hud_model::all_samples` labels carry an `H1`-style prefix; drop it.
fn hud_slug(label: &str) -> String {
    let rest = match label.split_once(' ') {
        Some((tag, rest))
            if tag.starts_with('H') && tag[1..].chars().all(|c| c.is_ascii_digit()) =>
        {
            rest
        }
        _ => label,
    };
    slug(rest)
}

/// Open a headless window of `size`, render it, save the PNG, close it.
fn snap<V: Render + 'static>(
    cx: &mut HeadlessAppContext,
    path: &Path,
    (w, h): (f32, f32),
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> Result<()> {
    let window = cx.open_window(size(px(w), px(h)), build)?;
    cx.run_until_parked();
    let any: AnyWindowHandle = window.into();
    let image = cx.capture_screenshot(any)?;
    image.save(path)?;
    println!(
        "wrote {} ({}x{})",
        path.display(),
        image.width(),
        image.height()
    );
    cx.update_window(any, |_, window, _| window.remove_window())?;
    cx.run_until_parked();
    Ok(())
}

fn main() -> Result<()> {
    let dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/snapshots"));
    std::fs::create_dir_all(&dir)?;

    let text = gpui_platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::with_platform(text, Arc::new(()), || {
        gpui_platform::current_headless_renderer()
    });
    if let Err(error) = cx.update(load_system_fonts) {
        eprintln!("snapshots: {error:#}");
    }

    let keys = KeyLabels::from_bindings(&keybindings::defaults(), Platform::current());
    for (index, (label, state)) in all_samples().into_iter().enumerate() {
        let path = dir.join(format!("hud-{:02}-{}.png", index + 1, hud_slug(label)));
        let keys = keys.clone();
        snap(&mut cx, &path, HUD_SIZE, move |_, cx| {
            cx.new(|_| Scene::new(move || desktop(hud_island(&state, &keys, None))))
        })?;
    }

    let popovers = [
        ("default", PopoverModel::sample()),
        ("attention", PopoverModel::sample_attention()),
    ];
    for (name, model) in popovers {
        for (palette, theme) in palettes() {
            let model = model.clone();
            let path = dir.join(format!("popover-{name}-{palette}.png"));
            snap(&mut cx, &path, POPOVER_SIZE, move |_, cx| {
                cx.new(|_| {
                    Scene::new(move || {
                        let emit: PopoverEmit = Rc::new(|_, _, _| {});
                        ground(theme.palette.ground, popover_view(&model, &theme, emit))
                    })
                })
            })?;
        }
    }

    for pane in Pane::all() {
        for (palette, theme) in palettes() {
            let mut model = SettingsModel::sample();
            model.pane = pane;
            let path = dir.join(format!("settings-{}-{palette}.png", slug(pane.title())));
            snap(&mut cx, &path, SETTINGS_SIZE, move |_, cx| {
                cx.new(|_| {
                    Scene::new(move || {
                        let emit: SettingsEmit = Rc::new(|_, _, _| {});
                        ground(theme.palette.ground, settings_view(&model, &theme, emit))
                    })
                })
            })?;
        }
    }

    // Linux Keybindings: read-only table with the Hyprland config write.
    for (palette, theme) in palettes() {
        let mut model = SettingsModel::sample_linux();
        model.pane = Pane::Keybindings;
        let path = dir.join(format!("settings-keybindings-linux-{palette}.png"));
        snap(&mut cx, &path, SETTINGS_SIZE, move |_, cx| {
            cx.new(|_| {
                Scene::new(move || {
                    let emit: SettingsEmit = Rc::new(|_, _, _| {});
                    ground(theme.palette.ground, settings_view(&model, &theme, emit))
                })
            })
        })?;
    }

    // Model pane with the streaming model selected: the latency card shows.
    for (palette, theme) in palettes() {
        let mut model = SettingsModel::sample_with_model(ModelId::NemotronStreamingInt8);
        model.pane = Pane::Model;
        let path = dir.join(format!("settings-model-streaming-{palette}.png"));
        snap(&mut cx, &path, SETTINGS_SIZE, move |_, cx| {
            cx.new(|_| {
                Scene::new(move || {
                    let emit: SettingsEmit = Rc::new(|_, _, _| {});
                    ground(theme.palette.ground, settings_view(&model, &theme, emit))
                })
            })
        })?;
    }

    let welcomes = [
        ("first-run", WelcomeModel::sample()),
        ("downloading", WelcomeModel::sample_downloading()),
        ("linux-first-run", WelcomeModel::sample_linux()),
        (
            "linux-downloading",
            WelcomeModel::sample_linux_downloading(),
        ),
    ];
    for (name, model) in welcomes {
        for (palette, theme) in palettes() {
            let size = (WELCOME_W, model.window_height());
            let model = model.clone();
            let path = dir.join(format!("welcome-{name}-{palette}.png"));
            snap(&mut cx, &path, size, move |_, cx| {
                cx.new(|_| {
                    Scene::new(move || {
                        let emit: WelcomeEmit = Rc::new(|_, _, _| {});
                        ground(theme.palette.ground, welcome_view(&model, &theme, emit))
                    })
                })
            })?;
        }
    }
    Ok(())
}
