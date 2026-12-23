//! Offscreen snapshots: renders every view state to a PNG, with no display.
//!
//! The overlay states sit on a mid-grey two-colour gradient so the pill's edges
//! show; it is always dark, so it has one image each, not one per palette. The
//! panel, Setup and every Settings pane render in both palettes, for macOS and
//! for Omarchy.
//!
//! Needs the `snapshots` feature (GPUI's headless test platform) and, on
//! Linux, a Vulkan ICD for the software renderer (lavapipe):
//!
//! ```sh
//! cargo run -p jisuno-ui --example snapshots --features snapshots -- target/snapshots
//! ```
//!
//! The first argument is the directory (default `target/snapshots`); a second
//! one draws only the images whose name contains it.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use anyhow::Result;
use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, rgb, size, AnyWindowHandle, App,
    Context, Div, Entity, HeadlessAppContext, Render, Window,
};
use jisuno_ui::hud_model::{all_samples, LONG_SAMPLE_NAME};
use jisuno_ui::hud_view::{load_system_fonts, HudLayout, HudView};
use jisuno_ui::popover_model::{PopoverModel, RecentItem};
use jisuno_ui::popover_view::popover_view;
use jisuno_ui::settings_model::{Pane, SettingsModel};
use jisuno_ui::settings_view::settings_view;
use jisuno_ui::setup_model::{SetupModel, SetupStep};
use jisuno_ui::setup_view::setup_view;
use jisuno_ui::status_model::{ModelPresence, Need, System};
use jisuno_ui::tokens::{
    Theme, POPOVER_W, REM_PX, SETTINGS_WINDOW_H, SETTINGS_WINDOW_W, SETUP_H, SETUP_W,
};

const POPOVER_SIZE: (f32, f32) = (POPOVER_W + 40.0, 560.0);
const SETTINGS_SIZE: (f32, f32) = (SETTINGS_WINDOW_W, SETTINGS_WINDOW_H);

/// A render root that calls a draw closure each frame, at a rem size.
struct Scene {
    draw: Box<dyn Fn() -> Div>,
    zoom: f32,
}

impl Render for Scene {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        window.set_rem_size(px(REM_PX * self.zoom));
        (self.draw)()
    }
}

/// Mid-grey desktop stand-in behind the overlay.
fn desktop(child: impl IntoElement) -> Div {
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

/// Lowercase, runs of non-alphanumerics become one `-`.
fn slug(text: &str) -> String {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("-")
        .to_lowercase()
}

struct Studio {
    cx: HeadlessAppContext,
    dir: PathBuf,
    only: String,
}

impl Studio {
    /// Open a headless window, render it, save the PNG, close it.
    fn snap<V: Render + 'static>(
        &mut self,
        name: &str,
        (w, h): (f32, f32),
        build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
    ) -> Result<()> {
        if !name.contains(&self.only) {
            return Ok(());
        }
        let window = self.cx.open_window(size(px(w), px(h)), build)?;
        self.cx.run_until_parked();
        let any: AnyWindowHandle = window.into();
        // A second frame: views that read their last layout (the overlay's
        // scroll thumb) draw from it.
        self.cx
            .update_window(any, |_, window, _| window.refresh())?;
        self.cx.run_until_parked();
        let image = self.cx.capture_screenshot(any)?;
        let path = self.dir.join(format!("{name}.png"));
        image.save(&path)?;
        println!("wrote {}", path.display());
        self.cx
            .update_window(any, |_, window, _| window.remove_window())?;
        self.cx.run_until_parked();
        Ok(())
    }

    /// One image per palette.
    fn both(
        &mut self,
        name: &str,
        size: (f32, f32),
        zoom: f32,
        draw: impl Fn(&Theme) -> Div + Clone + 'static,
    ) -> Result<()> {
        for (palette, theme) in [
            ("light", Theme::quiet_light()),
            ("dark", Theme::quiet_dark()),
        ] {
            let draw = draw.clone();
            self.snap(&format!("{name}-{palette}"), size, move |_, cx| {
                cx.new(|_| Scene {
                    draw: Box::new(move || draw(&theme)),
                    zoom,
                })
            })?;
        }
        Ok(())
    }
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let dir = PathBuf::from(args.next().unwrap_or_else(|| "target/snapshots".into()));
    std::fs::create_dir_all(&dir)?;
    let text = gpui_platform::current_platform(true).text_system();
    let mut cx = HeadlessAppContext::with_platform(text, Arc::new(()), || {
        gpui_platform::current_headless_renderer()
    });
    if let Err(error) = cx.update(load_system_fonts) {
        eprintln!("snapshots: {error:#}");
    }
    let mut studio = Studio {
        cx,
        dir,
        only: args.next().unwrap_or_default(),
    };

    // The overlay, plus the wide caret layout above and below the line.
    let hud = |studio: &mut Studio, name: String, state, layout: HudLayout| {
        studio.snap(&name, layout.window_size(), move |_, cx| {
            let hud = cx.new(|_| HudView::new(state, None).with_layout(layout));
            cx.new(|_| Scene {
                draw: Box::new(move || desktop(hud.clone())),
                zoom: 1.0,
            })
        })
    };
    for (index, (label, state)) in all_samples().into_iter().enumerate() {
        let name = format!("hud-{:02}-{}", index + 1, slug(label));
        if label == LONG_SAMPLE_NAME {
            for (place, anchor_bottom) in [("below", false), ("above", true)] {
                let layout = HudLayout {
                    text_w: 756.0,
                    anchor_bottom,
                };
                hud(
                    &mut studio,
                    format!("{name}-{place}-wide"),
                    state.clone(),
                    layout,
                )?;
            }
        }
        hud(&mut studio, name, state, HudLayout::default())?;
    }

    for (platform, system) in [("mac", System::MacOs), ("omarchy", System::Omarchy)] {
        let mut busy = PopoverModel::sample(system);
        busy.access_open = true;
        busy.toast = Some("Copied".into());
        busy.status.key_paused_by = Some("Terminal".into());
        busy.status.model = ModelPresence::Downloading { percent: 42 };
        let mut update = PopoverModel::sample(system);
        update.status.needs = vec![Need::Accessibility];
        update.status.updated_to = Some("0.4.0".into());
        let mut panels = vec![
            ("ready", PopoverModel::sample(system)),
            ("needs-you", PopoverModel::sample_needs_you(system)),
            ("busy", busy),
        ];
        if system == System::MacOs {
            panels.push(("update", update));
        }
        for (name, model) in panels {
            studio.both(
                &format!("panel-{platform}-{name}"),
                POPOVER_SIZE,
                1.0,
                move |theme| {
                    div()
                        .size_full()
                        .bg(rgb(theme.palette.ground))
                        .p(px(20.0))
                        .child(popover_view(&model, theme, Rc::new(|_, _, _| {})))
                },
            )?;
        }

        let first = SetupModel::sample(system);
        let mut steps = vec![("1-first", first.clone())];
        for (name, step) in [
            ("2-microphone", SetupStep::Microphone),
            ("3-accessibility", SetupStep::Accessibility),
            ("4-connect", SetupStep::Connect),
            ("5-try", SetupStep::TryIt),
        ] {
            if first.steps().contains(&step) {
                let mut model = first.clone();
                model.status.model = ModelPresence::Downloading { percent: 42 };
                model.focus = Some(step);
                model.files_open = true;
                if step == SetupStep::TryIt {
                    model.status.model = ModelPresence::Cold;
                    model.status.needs.clear();
                }
                steps.push((name, model));
            }
        }
        let mut done = first;
        done.status.model = ModelPresence::Warm;
        done.status.needs.clear();
        done.tried = Some(RecentItem {
            text: "the quick brown fox jumps over the lazy dog".into(),
            word_confidence: vec![0.97, 0.95, 0.42, 0.96, 0.63, 0.93, 0.97, 0.9, 0.95],
            not_inserted: false,
        });
        steps.push(("6-done", done));
        for (name, model) in steps {
            studio.both(
                &format!("setup-{platform}-{name}"),
                (SETUP_W, SETUP_H),
                1.0,
                move |theme| setup_view(&model, theme, Rc::new(|_, _, _| {})),
            )?;
        }

        for pane in Pane::ALL {
            for (state, mut model) in [
                ("", SettingsModel::sample(system)),
                ("-problems", SettingsModel::sample_with_problems(system)),
            ] {
                model.pane = pane;
                let name = format!("settings-{platform}-{}{state}", slug(pane.title(system)));
                studio.both(&name, SETTINGS_SIZE, 1.0, move |theme| {
                    settings_view(&model, theme, Rc::new(|_, _, _| {}))
                })?;
            }
        }
    }

    // Searched, zoomed and resized: the view fills its window.
    let mut model = SettingsModel::sample(System::MacOs);
    model.query = "clip".into();
    model.searching = true;
    for (name, size, zoom) in [
        ("search", SETTINGS_SIZE, 1.0),
        ("zoom-130", (1180.0, 760.0), 1.3),
        ("zoom-80", SETTINGS_SIZE, 0.8),
    ] {
        let mut model = model.clone();
        model.zoom = zoom;
        studio.both(&format!("settings-{name}"), size, zoom, move |theme| {
            settings_view(&model, theme, Rc::new(|_, _, _| {}))
        })?;
    }
    Ok(())
}
