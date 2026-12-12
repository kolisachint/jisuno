//! Popover window: the GPUI window under the status item (`app-ui.md` §4).
//!
//! The status click sends [`MenuAction::TogglePopover`][jisuno_platform::status_item::MenuAction]
//! over the menu channel; the tick drains it here. The window closes on
//! focus loss (polled in the tick), on Esc (the tap path), on a second
//! click, and on intents that leave it (Settings, Quit). Row clicks arrive
//! as [`PopoverIntent`]s over a dedicated channel and are drained the same
//! way, so no `Rc<RefCell<AppState>>` plumbing is needed.
//!
//! The Settings window lives here too (same channel pattern, single
//! instance): every control writes its file atomically and hot reload
//! applies it; the tick refreshes the model from live state.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use gpui::{
    prelude::*, px, size, AnyWindowHandle, App, Bounds, Context, Entity, FocusHandle, Point,
    TitlebarOptions, Window, WindowBounds, WindowOptions,
};
use jisuno_logic::hyprland;
use jisuno_logic::keybindings::{Command as KeyCommand, Key, Keybindings, Platform};
use jisuno_logic::settings::{self, ConfigDir};
use jisuno_platform::keys::KeyEvent;
use jisuno_platform::permissions::{self, Pane as PlatformPane};
use jisuno_ui::popover_model::{
    ModelPresence, ModelState as PopoverModelState, PermissionPane, Permissions, PopoverIntent,
    PopoverModel, RecentItem,
};
use jisuno_ui::popover_view::{popover_view, PopoverEmit};
use jisuno_ui::settings_model::{
    apply_zoom, command_rows, feed_recorded_key, file_rows, performance_rows, zoom_change_for_key,
    AppearanceModel, AudioModel, CardStatus, GeneralModel, KeybindingRow, LatencyModel, ModelFacts,
    ModelId, ModelPaneModel, Pane as SettingsPane, PerfRow, RecordOutcome, SettingsIntent,
    SettingsModel, WorkspaceRow,
};
use jisuno_ui::settings_view::{settings_view, SettingsEmit};
use jisuno_ui::tokens::{
    Theme, POPOVER_W, REM_PX, SETTINGS_MIN_H, SETTINGS_MIN_W, SETTINGS_WINDOW_H, SETTINGS_WINDOW_W,
};
use jisuno_ui::welcome_model::{
    DownloadProgress, LinuxSteps, PermissionKind, WelcomeIntent, WelcomeModel, MODEL_TOTAL_MB,
};
use jisuno_ui::welcome_view::{welcome_view, WelcomeEmit};

use super::model::{latency_of, model_id_part, model_ref, ModelState as AppModelState};
use super::state::AppState;

/// Toast lifetime after `CopyRecent` (§4: `Copied`).
const TOAST_MS: u64 = 1500;
/// How long the Settings audio picker reuses one device enumeration.
const DEVICE_CACHE_MS: u64 = 5000;
/// Prefix of a Recent entry that is a voice command (not dictated text),
/// shared with [`jisuno_ui::popover_model`]: written when the entry is
/// pushed; read back here for the popover row.
pub(crate) use jisuno_ui::popover_model::COMMAND_RECENT_PREFIX;

/// The live popover window and the model it last rendered.
pub(crate) struct PopoverHandle {
    pub(crate) window: AnyWindowHandle,
    pub(crate) view: Entity<PopoverRoot>,
    pub(crate) was_active: bool,
    pub(crate) last_model: PopoverModel,
    /// [`AppState::popover_fingerprint`] at the last model rebuild.
    pub(crate) fingerprint: u64,
}

/// The GPUI view: a rendered [`PopoverModel`] plus the intent callback.
pub(crate) struct PopoverRoot {
    /// Linux: keyboard focus for the Esc handler (the layer surface is
    /// on-demand keyboard). Unread on macOS.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    focus: FocusHandle,
    model: PopoverModel,
    theme: Theme,
    emit: PopoverEmit,
}

impl Render for PopoverRoot {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let view = popover_view(&self.model, &self.theme, self.emit.clone());
        #[cfg(target_os = "linux")]
        let view = {
            // Esc closes the popover: Wayland has no global key tap and
            // the popover owns its keys while it has focus.
            let emit = self.emit.clone();
            gpui::div()
                .track_focus(&self.focus)
                .on_key_down(move |event: &gpui::KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        emit(PopoverIntent::Dismiss, window, cx);
                    }
                })
                .child(view)
        };
        view
    }
}

impl AppState {
    /// Build the popover model from live state (§4).
    pub(crate) fn popover_model(&self) -> PopoverModel {
        let presence = if let Some(active) = &self.download {
            if active.cancelled() {
                ModelPresence::Cancelling
            } else {
                ModelPresence::Downloading {
                    percent: active.percent,
                }
            }
        } else {
            match self.model_state {
                AppModelState::Warm => ModelPresence::Warm,
                AppModelState::Loading { .. } => ModelPresence::Loading,
                // A failed load is retried on the next hold, so it reads as cold.
                AppModelState::Unloaded | AppModelState::Failed if self.model_present => {
                    ModelPresence::Cold
                }
                AppModelState::Unloaded | AppModelState::Failed => ModelPresence::NotDownloaded,
            }
        };
        let recent = self
            .recent
            .iter()
            .rev()
            .take(5)
            .map(|entry| {
                let (command, text) = entry
                    .text
                    .strip_prefix(COMMAND_RECENT_PREFIX)
                    .map(|rest| (true, rest.to_string()))
                    .unwrap_or((false, entry.text.clone()));
                RecentItem {
                    text,
                    command,
                    failed: entry.tag.as_deref() == Some("failed"),
                    not_inserted: entry.tag.as_deref() == Some("not inserted"),
                }
            })
            .collect();
        PopoverModel {
            model_name: self.model_name.clone(),
            model: PopoverModelState {
                presence,
                unload_after_idle_min: self.settings.unload_after_idle_min,
            },
            permissions: Permissions {
                microphone: self.perm_granted[0],
                accessibility: self.perm_granted[1],
                input_monitoring: self.perm_granted[2],
            },
            secure_input_holder: self
                .secure_now
                .then(|| {
                    self.announced_secure
                        .last()
                        .cloned()
                        .unwrap_or_else(|| "unknown".to_string())
                })
                .filter(|holder| !holder.is_empty()),
            recent,
            toast: self
                .popover_toast
                .as_ref()
                .filter(|(_, at)| at.elapsed() < Duration::from_millis(TOAST_MS))
                .map(|(toast, _)| toast.clone()),
        }
    }

    /// Digest of every input [`Self::popover_model`] and [`Self::ui_theme`]
    /// read. The tick compares it to the last rebuild and skips the rebuild
    /// when nothing changed.
    pub(crate) fn popover_fingerprint(&self, cx: &App) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.model_name.hash(&mut hasher);
        self.download
            .as_ref()
            .map(|active| active.percent)
            .hash(&mut hasher);
        std::mem::discriminant(&self.model_state).hash(&mut hasher);
        self.model_present.hash(&mut hasher);
        self.settings.unload_after_idle_min.hash(&mut hasher);
        self.perm_granted.hash(&mut hasher);
        self.secure_now.hash(&mut hasher);
        self.announced_secure.last().hash(&mut hasher);
        for entry in self.recent.iter().rev().take(5) {
            entry.text.hash(&mut hasher);
            entry.tag.hash(&mut hasher);
        }
        self.popover_toast
            .as_ref()
            .filter(|(_, at)| at.elapsed() < Duration::from_millis(TOAST_MS))
            .map(|(toast, _)| toast.clone())
            .hash(&mut hasher);
        let theme = self.theme_good.current();
        theme.name.hash(&mut hasher);
        theme.appearance.hash(&mut hasher);
        theme.accent_dictate.hash(&mut hasher);
        theme.accent_command.hash(&mut hasher);
        theme.hud_style.hash(&mut hasher);
        theme.show_latency.hash(&mut hasher);
        matches!(
            cx.window_appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        )
        .hash(&mut hasher);
        hasher.finish()
    }

    /// Current theme: `theme.json`, following the system unless `fixed`.
    pub(crate) fn ui_theme(&self, cx: &App) -> Theme {
        let current = self.theme_good.current();
        let value = serde_json::json!({
            "name": current.name,
            "appearance": current.appearance,
            "accent_dictate": current.accent_dictate,
            "accent_command": current.accent_command,
            "hud": { "style": current.hud_style, "show_latency": current.show_latency },
        });
        let system_dark = matches!(
            cx.window_appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        );
        Theme::from_theme_json(&value, system_dark).unwrap_or_else(|_| {
            if system_dark {
                Theme::quiet_dark()
            } else {
                Theme::quiet_light()
            }
        })
    }

    /// Toggle the popover: close it if open, else open it under the item.
    pub(crate) fn toggle_popover(&mut self, cx: &mut App) {
        if self.popover.is_some() {
            self.close_popover(cx, "toggle");
            return;
        }
        // The click that closed the popover on focus loss is the same click
        // that sends this toggle (mouse-up on the status item): reopening
        // here flashed the popover closed and open again.
        if toggle_follows_focus_close(self.popover_focus_closed_at, Instant::now()) {
            self.popover_focus_closed_at = None;
            self.log("popover toggle ignored (closed by the same click)");
            return;
        }
        self.open_popover(cx);
    }

    /// Close the popover if it is open (Esc path, focus loss). Dropping
    /// the handle alone leaves the GPUI window alive (handles are plain
    /// ids), so remove the window first or every cycle leaks a surface.
    pub(crate) fn close_popover(&mut self, cx: &mut App, why: &str) {
        if let Some(handle) = self.popover.take() {
            let _ = handle.window.update(cx, |_, window, _| {
                window.remove_window();
            });
            self.log(&format!("popover closed ({why})"));
        }
    }

    fn open_popover(&mut self, cx: &mut App) {
        let model = self.popover_model();
        let theme = self.ui_theme(cx);
        let height = popover_height(&model);
        let screen = Self::display_metrics(cx);
        // Anchor under the status item like a click: right-aligned to the
        // button frame. When the frame is unavailable (early startup,
        // debug-open before the button has a window), fall back to the
        // right edge under the status area rather than the centre, so the
        // popover still lands where a click would put it.
        let fallback_x = (screen.width - f64::from(POPOVER_W) - 8.0).max(8.0);
        let (mut x, y) = self
            .status
            .button_frame()
            .map(|(bx, _by, bw, _bh)| {
                (
                    (bx + bw - f64::from(POPOVER_W))
                        .clamp(8.0, screen.width - f64::from(POPOVER_W) - 8.0),
                    screen.usable_top + 4.0,
                )
            })
            .unwrap_or((fallback_x, screen.usable_top + 4.0));
        x = x.max(8.0);
        let bounds = Bounds {
            origin: Point {
                x: px(x as f32),
                y: px(y as f32),
            },
            size: size(px(POPOVER_W), px(height)),
        };
        let sender = self.popover_tx.clone();
        let emit: PopoverEmit = std::rc::Rc::new(
            move |intent: PopoverIntent, _window: &mut Window, _cx: &mut App| {
                let _ = sender.send(intent);
            },
        );
        let model_open = model.clone();
        let theme_open = theme;
        let emit_open = emit.clone();
        let fingerprint = self.popover_fingerprint(cx);
        match cx.open_window(
            popover_window_options(bounds, screen.usable_top),
            |_, cx| {
                cx.new(|cx| PopoverRoot {
                    focus: cx.focus_handle(),
                    model: model_open,
                    theme: theme_open,
                    emit: emit_open,
                })
            },
        ) {
            Ok(handle) => {
                #[cfg(target_os = "linux")]
                let _ = handle.update(cx, |root, window, cx| window.focus(&root.focus, cx));
                // The pop-up panel already floats above other apps; bringing
                // the app forward as well makes it key at once, so it never
                // opens behind the frontmost window and Esc reaches it.
                #[cfg(target_os = "macos")]
                cx.activate(true);
                self.log(&format!("popover open ({:.0},{:.0})", x, y));
                self.popover = Some(PopoverHandle {
                    window: handle.into(),
                    view: handle_entity(cx, &handle),
                    was_active: false,
                    last_model: model,
                    fingerprint,
                });
            }
            Err(e) => self.log(&format!("popover open failed: {e:#}")),
        }
    }

    /// Drain row clicks from the popover view.
    pub(crate) fn drain_popover(&mut self, cx: &mut App) {
        let mut intents = Vec::new();
        while let Ok(intent) = self.popover_rx.try_recv() {
            intents.push(intent);
        }
        for intent in intents {
            self.log(&format!("popover intent: {intent:?}"));
            self.handle_popover_intent(cx, intent);
        }
    }

    fn handle_popover_intent(&mut self, cx: &mut App, intent: PopoverIntent) {
        match intent {
            PopoverIntent::WarmModel => self.start_load(cx, "popover"),
            PopoverIntent::UnloadModel => self.unload_model("popover"),
            PopoverIntent::DownloadModel => {
                self.start_download(model_id_part(&self.model_name).to_string())
            }
            PopoverIntent::CopyRecent(index) => {
                let text = self
                    .popover_model()
                    .recent_rows()
                    .get(index)
                    .map(|item| item.display_text());
                if let Some(text) = text {
                    copy_to_clipboard(&text);
                    self.popover_toast = Some(("Copied".to_string(), Instant::now()));
                }
            }
            PopoverIntent::OpenPermissionPane(pane) => {
                let platform = match pane {
                    PermissionPane::Microphone => PlatformPane::Microphone,
                    PermissionPane::Accessibility => PlatformPane::Accessibility,
                    PermissionPane::InputMonitoring => PlatformPane::InputMonitoring,
                };
                if let Err(e) = permissions::open_settings_pane(platform) {
                    self.log(&format!("open settings pane: {e:#}"));
                }
            }
            PopoverIntent::OpenSettings => self.open_settings(cx),
            PopoverIntent::Quit => self.quit_requested = true,
            PopoverIntent::Dismiss => self.close_popover(cx, "escape"),
        }
    }

    /// Refresh the showing popover and close it on focus loss (§4: Esc
    /// closes; a click outside dismisses the transient window).
    pub(crate) fn poll_popover(&mut self, cx: &mut App) {
        if self.popover.is_none() {
            return;
        }
        let fingerprint = self.popover_fingerprint(cx);
        let Some(handle) = self.popover.as_mut() else {
            return;
        };
        let active = handle
            .window
            .update(cx, |_, window, _| window.is_window_active())
            .unwrap_or(false);
        if active {
            handle.was_active = true;
        } else if handle.was_active {
            // Only an observed-active panel closes on focus loss. Closing
            // a never-active panel here raced the open (click, debug-open
            // or voice menu): AppKit briefly reports inactive while the
            // panel activates, which opened and closed the popover by
            // itself. A never-active panel still closes via toggle/Esc.
            self.close_popover(cx, "focus lost");
            self.popover_focus_closed_at = Some(Instant::now());
            return;
        }
        if fingerprint != handle.fingerprint {
            handle.fingerprint = fingerprint;
            let model = self.popover_model();
            let theme = self.ui_theme(cx);
            let Some(handle) = self.popover.as_mut() else {
                return;
            };
            if model != handle.last_model {
                handle.last_model = model.clone();
                handle.view.update(cx, |view, cx| {
                    view.model = model;
                    view.theme = theme;
                    cx.notify();
                });
            }
        }
    }
}

/// Copy text to the Wayland clipboard via `wl-copy` (it forks to serve the
/// selection, so it runs quiet).
#[cfg(target_os = "linux")]
pub(crate) fn copy_to_clipboard(text: &str) {
    use jisuno_platform::hyprctl;
    let result = hyprctl::run_quiet(
        "wl-copy",
        &[],
        Some(text.as_bytes()),
        hyprctl::QUERY_TIMEOUT,
    );
    if let Err(e) = result {
        eprintln!("jisuno app: wl-copy failed: {e:#}");
    }
}

/// Copy text to the system clipboard via `pbcopy` (no lingering state). The
/// child is reaped on a short-lived thread so it never lingers as a zombie.
#[cfg(target_os = "macos")]
pub(crate) fn copy_to_clipboard(text: &str) {
    use std::io::Write as _;
    use std::process::Stdio;

    let mut child = match std::process::Command::new("pbcopy")
        .stdin(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(e) => {
            eprintln!("jisuno app: pbcopy failed: {e:#}");
            return;
        }
    };
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(text.as_bytes());
    }
    std::thread::spawn(move || {
        let _ = child.wait();
    });
}

/// Window height for the model: base chrome plus one row per Recent entry
/// (or the one `Nothing yet.` row), measured against `popover_view`.
/// How soon after a focus-loss close a status-item toggle counts as the
/// same click (the close happens on mouse-down, the toggle on mouse-up).
const POPOVER_RECLICK_MS: u64 = 400;

/// True when a toggle at `now` is the tail of the click that just closed the
/// popover on focus loss (at `closed_at`), so it must not reopen it.
fn toggle_follows_focus_close(closed_at: Option<Instant>, now: Instant) -> bool {
    closed_at.is_some_and(|at| {
        now.saturating_duration_since(at) < Duration::from_millis(POPOVER_RECLICK_MS)
    })
}

/// Window options for the popover at `bounds` (macOS: a transparent panel
/// under the status item). A pop-up panel: above every normal and floating
/// window (so it never opens behind the frontmost app), on every Space, and
/// non-activating, so it takes the keyboard without pulling the frontmost
/// app out of focus (dictation still lands there once it closes).
#[cfg(target_os = "macos")]
fn popover_window_options(bounds: Bounds<gpui::Pixels>, _screen_top: f64) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        focus: true,
        show: true,
        kind: gpui::WindowKind::PopUp,
        is_movable: false,
        window_background: gpui::WindowBackgroundAppearance::Transparent,
        ..Default::default()
    }
}

/// Window options for the popover on Linux: a layer-shell surface anchored
/// top-right under the bar, keyboard on demand. Esc closes it through the
/// Hyprland bind (see `wanted_session_binds`).
#[cfg(target_os = "linux")]
fn popover_window_options(bounds: Bounds<gpui::Pixels>, screen_top: f64) -> WindowOptions {
    use jisuno_ui::hud_layer::{layer_window_options, popover_layer_options};
    let layer = popover_layer_options(screen_top as f32 + 4.0, 8.0);
    let height = bounds.size.height.to_f64() as f32;
    let mut options = layer_window_options(layer, POPOVER_W, height);
    options.focus = true;
    options
}

fn popover_height(model: &PopoverModel) -> f32 {
    let mut height = 469.0;
    height += 33.0 * model.recent_rows().len().max(1) as f32;
    if model.secure_input_holder.is_some() {
        height += 45.0;
    }
    if model.toast.is_some() {
        height += 30.0;
    }
    height
}

/// Reborrow the typed entity from the freshly opened window handle.
fn handle_entity(cx: &mut App, handle: &gpui::WindowHandle<PopoverRoot>) -> Entity<PopoverRoot> {
    handle
        .update(cx, |_, _, cx| cx.entity())
        .expect("popover window just opened")
}

/// The live Settings window (single instance) and its intent channel drain.
/// `last` mirrors the view's model so the tick can refresh it from live
/// state without asking the entity.
pub(crate) struct SettingsHandle {
    pub(crate) window: AnyWindowHandle,
    pub(crate) view: Entity<SettingsRoot>,
    pub(crate) last: SettingsModel,
}

impl SettingsHandle {
    fn set_model(&mut self, cx: &mut App, model: SettingsModel, theme: Theme) {
        self.last = model.clone();
        self.view.update(cx, |view, cx| {
            view.theme = theme;
            view.model = model;
            cx.notify();
        });
    }
}

/// The GPUI view: a rendered [`SettingsModel`] plus the intent callback.
/// The view fills the window (it resizes), and the window's rem size
/// follows `model.zoom`, which scales every Settings length.
pub(crate) struct SettingsRoot {
    model: SettingsModel,
    theme: Theme,
    emit: SettingsEmit,
    focus: FocusHandle,
}

impl Render for SettingsRoot {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        window.set_rem_size(px(REM_PX * self.model.zoom));
        let emit = self.emit.clone();
        let recording = self.model.recording.is_some();
        gpui::div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(move |event: &gpui::KeyDownEvent, window, cx| {
                // Key recording owns the keyboard while a cell is armed.
                if recording {
                    return;
                }
                let mods = event.keystroke.modifiers;
                let command = if cfg!(target_os = "macos") {
                    mods.platform
                } else {
                    mods.control
                };
                if let Some(change) = zoom_change_for_key(&event.keystroke.key, command) {
                    emit(SettingsIntent::Zoom(change), window, cx);
                }
            })
            .child(settings_view(&self.model, &self.theme, self.emit.clone()))
    }
}

impl AppState {
    /// Open Settings, or bring it to the front if it is already open.
    /// ⌃⌥, and the `jisuno.settings` action land here.
    pub(crate) fn open_settings(&mut self, cx: &mut App) {
        if self.bench_report.is_none() {
            self.bench_report = load_cached_bench();
        }
        if let Some(handle) = &self.settings_win {
            let _ = handle.window.update(cx, |_, window, _| {
                window.activate_window();
            });
            // Hyprland ignores the client's own activation request, so the
            // active toplevel stays put. Ask the compositor to focus it.
            #[cfg(target_os = "linux")]
            {
                let pid = i32::try_from(std::process::id()).unwrap_or(-1);
                match jisuno_platform::hyprctl::focus_own_window(pid, "Settings") {
                    Ok(()) => self.log("settings focused (hyprland)"),
                    Err(e) => self.log(&format!("settings focus failed: {e:#}")),
                }
            }
            self.log("settings already open (focused)");
            return;
        }
        let model = self.settings_model(None);
        let theme = self.ui_theme(cx);
        let sender = self.settings_tx.clone();
        let emit: SettingsEmit = std::rc::Rc::new(
            move |intent: SettingsIntent, _window: &mut Window, _cx: &mut App| {
                let _ = sender.send(intent);
            },
        );
        let model_open = model.clone();
        let emit_open = emit.clone();
        let screen = Self::display_metrics(cx);
        let win_w = SETTINGS_WINDOW_W;
        let win_h = SETTINGS_WINDOW_H;
        let win_bounds = Bounds {
            origin: Point {
                x: px(((screen.width - f64::from(win_w)) / 2.0).max(0.0) as f32),
                y: px((screen.usable_top
                    + ((screen.height - screen.usable_top - f64::from(win_h)) / 2.0))
                    .max(screen.usable_top) as f32),
            },
            size: size(px(win_w), px(win_h)),
        };
        match cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(win_bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Settings".into()),
                    ..Default::default()
                }),
                focus: true,
                show: true,
                is_resizable: true,
                window_min_size: Some(size(px(SETTINGS_MIN_W), px(SETTINGS_MIN_H))),
                app_id: Some("jisuno".into()),
                ..Default::default()
            },
            |_, cx| {
                cx.new(|cx| SettingsRoot {
                    model: model_open,
                    theme,
                    emit: emit_open,
                    focus: cx.focus_handle(),
                })
            },
        ) {
            Ok(handle) => {
                self.log("settings open");
                // Focus the view so Cmd/Ctrl +/-/0 reach it straight away.
                let _ = handle.update(cx, |view, window, cx| {
                    window.focus(&view.focus, cx);
                });
                self.settings_win = Some(SettingsHandle {
                    window: handle.into(),
                    last: model.clone(),
                    view: handle
                        .update(cx, |_, _, cx| cx.entity())
                        .expect("settings window just opened"),
                });
            }
            Err(e) => self.log(&format!("settings open failed: {e:#}")),
        }
    }

    /// Build the [`SettingsModel`] from live state. `keep` carries the parts
    /// the host never rebuilds: the selected pane and any in-progress
    /// keybinding recording, conflict, error or warning.
    pub(crate) fn settings_model(&self, keep: Option<&SettingsModel>) -> SettingsModel {
        let s = &self.settings;
        let t = self.theme_good.current();
        let devices = audio_input_devices();
        let selected = match s.model {
            settings::Model::ParakeetV3Int8 => ModelId::V3,
            settings::Model::ParakeetV2Int8 => ModelId::V2,
            settings::Model::NemotronStreamingEnInt8 => ModelId::NemotronStreamingInt8,
        };
        let selected_file_id = selected.file_id();
        let downloaded = jisuno_asr::setup::Model::parse(selected_file_id)
            .map(|m| m.is_ready())
            .unwrap_or(false);
        let loaded_id = model_id_part(&self.model_name);
        let (warm, loading) = match self.model_state {
            AppModelState::Warm => (loaded_id == selected_file_id, false),
            AppModelState::Loading { .. } => (false, loaded_id == selected_file_id),
            _ => (false, false),
        };
        let (selected_download, _) = self.card_download(selected_file_id);
        let (builtin_commands, agent_commands) = command_rows(&self.voice_config);
        let workspaces: Vec<WorkspaceRow> = self
            .voice_config
            .workspaces
            .iter()
            .flat_map(|(name, windows)| windows.iter().map(|window| WorkspaceRow::of(name, window)))
            .collect();
        let dir = ConfigDir::resolve()
            .map(|dir| dir.root().display().to_string())
            .unwrap_or_else(|_| "~/.config/jisuno".to_string());
        let file_errors: Vec<(&'static str, String)> = self
            .last_config_error
            .as_ref()
            .and_then(|message| {
                let (file, _) = message.split_once(':')?;
                let file: &'static str = match file {
                    "settings.json" => "settings.json",
                    "keybindings.json" => "keybindings.json",
                    "theme.json" => "theme.json",
                    "voice-control-config.json" => "voice-control-config.json",
                    _ => return None,
                };
                Some((file, message.clone()))
            })
            .into_iter()
            .collect();
        let mut cards = ModelPaneModel::cards_for(selected, &model_facts(), |id| {
            let on_disk = jisuno_asr::setup::Model::parse(id.file_id())
                .map(|m| m.is_ready())
                .unwrap_or(false);
            match (id == selected && warm, on_disk) {
                (true, _) => CardStatus::Loaded,
                (false, true) => CardStatus::Downloaded,
                (false, false) => CardStatus::NotDownloaded,
            }
        });
        for card in &mut cards {
            (card.download, card.error) = self.card_download(card.id.file_id());
            card.notice = self.remove_notices.get(card.id.file_id()).cloned();
        }
        let keep_binding_ui = keep.filter(|_| self.key_capturing.is_some());
        let platform = Platform::current();
        let hyprland = if platform == Platform::Linux {
            hyprland_conf_facts()
        } else {
            HyprlandConfFacts::default()
        };
        SettingsModel {
            pane: keep
                .map(|model| model.pane)
                .unwrap_or(SettingsPane::General),
            version: env!("CARGO_PKG_VERSION").to_string(),
            general: GeneralModel {
                hud: match s.hud {
                    settings::Hud::Caret => "caret".into(),
                    settings::Hud::Notch => "notch".into(),
                    settings::Hud::Cursor => "cursor".into(),
                    settings::Hud::Off => "off".into(),
                },
                sounds: s.sounds,
                partials: s.partials,
                hud_confidence: s.hud_confidence,
                insert: match s.insert {
                    settings::Insert::Paste => "paste".into(),
                    settings::Insert::Type => "type".into(),
                },
                insert_type_apps: s.insert_type_apps.clone(),
                restore_clipboard: s.restore_clipboard,
                dictation_limit_s: s.dictation_limit_s,
                hands_free_silence_ms: s.hands_free_silence_ms,
                login_item: s.login_item,
                dictionary_words: s.dictionary.len(),
            },
            audio: AudioModel {
                input_device: if devices.iter().any(|device| device == &s.input_device) {
                    s.input_device.clone()
                } else if s.input_device == "system" {
                    "system".into()
                } else {
                    format!("{} (not connected)", s.input_device)
                },
                devices,
                testing_mic: false,
            },
            model: ModelPaneModel {
                selected,
                downloaded,
                warm,
                loading,
                download: selected_download,
                load_policy: match s.model_load {
                    settings::ModelLoad::OnDemand => "on_demand".into(),
                    settings::ModelLoad::AtLogin => "at_login".into(),
                },
                unload_after_idle_min: s.unload_after_idle_min,
                cards,
                // The latency card shows for the cache-aware model, at the
                // setting (or its default when null).
                latency: latency_of(&model_ref(s))
                    .map(LatencyModel::nemotron)
                    .and_then(|latency| ModelPaneModel::latency_for(selected, latency)),
            },
            keybinding_rows: keep_binding_ui
                .map(|model| model.keybinding_rows.clone())
                .unwrap_or_else(|| KeybindingRow::all_from(self.bindings_good.current())),
            recording: keep_binding_ui.and_then(|model| model.recording.clone()),
            pending_conflict: keep_binding_ui.and_then(|model| model.pending_conflict.clone()),
            keybinding_error: keep_binding_ui.and_then(|model| model.keybinding_error.clone()),
            keybinding_warning: keep_binding_ui.and_then(|model| model.keybinding_warning.clone()),
            builtin_commands,
            agent_commands,
            workspaces,
            appearance: AppearanceModel {
                name: t.name.clone(),
                appearance: t.appearance.clone(),
                accent_dictate: t.accent_dictate.clone(),
                accent_command: t.accent_command.clone(),
                hud_style: t.hud_style.clone(),
                show_latency: t.show_latency,
            },
            perf: self.bench_perf_rows(),
            bench_running: self.bench_running,
            files: file_rows(&dir, &file_errors),
            platform,
            hyprland_conf_written: hyprland.written,
            hyprland_source: hyprland.path.clone(),
            hyprland_source_detail: hyprland.settings_detail().to_string(),
            hyprland_omarchy: hyprland.omarchy,
            zoom: self.settings_zoom,
        }
    }

    /// Drain Settings row clicks.
    pub(crate) fn drain_settings(&mut self, cx: &mut App) {
        let mut intents = Vec::new();
        while let Ok(intent) = self.settings_rx.try_recv() {
            intents.push(intent);
        }
        for intent in intents {
            self.log(&format!("settings intent: {intent:?}"));
            self.handle_settings_intent(cx, intent);
        }
    }

    fn handle_settings_intent(&mut self, cx: &mut App, intent: SettingsIntent) {
        match intent {
            SettingsIntent::SelectPane(pane) => self.update_settings_model(cx, |model| {
                model.pane = pane;
            }),
            SettingsIntent::Zoom(change) => {
                self.settings_zoom = apply_zoom(self.settings_zoom, change);
                let zoom = self.settings_zoom;
                self.update_settings_model(cx, |model| model.zoom = zoom);
            }
            SettingsIntent::SetSetting { file, key, value } => {
                self.write_setting(cx, file, &key, value);
            }
            SettingsIntent::StartRecording { command, when } => {
                self.update_settings_model(cx, |model| {
                    model.recording = Some(jisuno_ui::settings_model::Recording {
                        command,
                        when,
                        live_display: "Press keys…".into(),
                    });
                    model.pending_conflict = None;
                    model.keybinding_error = None;
                    model.keybinding_warning = None;
                });
                self.key_capturing = Some((command, when));
                self.tap_capture.store(true, Ordering::SeqCst);
                self.restart_tap();
                self.log("keybinding recording started");
            }
            SettingsIntent::CancelRecording => {
                self.end_capture();
                self.update_settings_model(cx, |model| {
                    model.recording = None;
                    model.pending_conflict = None;
                });
            }
            SettingsIntent::ReplaceBinding => {
                self.end_capture();
                self.update_settings_model(cx, apply_pending_replace);
                self.persist_keybindings(cx);
            }
            SettingsIntent::ResetBinding(command) => {
                self.reset_keybinding_to_default(cx, command);
                self.persist_keybindings(cx);
            }
            SettingsIntent::OpenFile(name) => self.open_config_file(name),
            SettingsIntent::EditDictionary => {
                // An older settings.json has no `dictionary` yet: add an empty
                // one, so the file opens with the place to type the words.
                let has_key = ConfigDir::resolve()
                    .ok()
                    .and_then(|dir| std::fs::read_to_string(dir.settings_path()).ok())
                    .is_some_and(|text| text.contains("\"dictionary\""));
                if !has_key {
                    self.write_setting(cx, "settings", "dictionary", serde_json::json!({}));
                }
                self.open_config_file("settings.json");
            }
            SettingsIntent::CopyError(name) => {
                let message = self
                    .last_config_error
                    .clone()
                    .filter(|message| message.starts_with(name));
                if let Some(message) = message {
                    copy_to_clipboard(&message);
                }
            }
            SettingsIntent::DownloadModel(file_id) => self.start_download(file_id.to_string()),
            SettingsIntent::CancelDownload(file_id) => self.cancel_download(file_id, "settings"),
            SettingsIntent::RemoveModel(file_id) => self.remove_model(file_id),
            SettingsIntent::WarmModel => self.start_load(cx, "settings"),
            SettingsIntent::UnloadModel => self.unload_model("settings"),
            SettingsIntent::SelectModel(id) => self.write_setting(
                cx,
                "settings",
                "model",
                serde_json::Value::String(id.file_id().to_string()),
            ),
            SettingsIntent::SetLatency(ms) => self.write_setting(
                cx,
                "settings",
                "model_latency_ms",
                serde_json::Value::from(ms),
            ),
            SettingsIntent::TestMic => self.log("mic level meter comes later"),
            SettingsIntent::RunBench => self.run_bench(),
            SettingsIntent::WriteHyprlandConfig => self.write_hyprland_config_file(),
            SettingsIntent::CopyText(text) => copy_to_clipboard(&text),
        }
    }

    /// Leave capture mode: normal tap config, keys flow to apps again.
    fn end_capture(&mut self) {
        if self.key_capturing.is_some() {
            self.log("keybinding recording finished");
        }
        self.key_capturing = None;
        self.tap_capture.store(false, Ordering::SeqCst);
        self.restart_tap();
    }

    /// Feed one captured tap event into the in-progress recording (§9).
    /// A saved binding is persisted at once (hot reload applies it); a
    /// conflict or error shows inline; Esc cancels and keeps the old bind.
    pub(crate) fn feed_capture(&mut self, cx: &mut App, event: &KeyEvent) {
        if self.settings_win.is_none() {
            self.end_capture();
            return;
        }
        let key = match event {
            KeyEvent::Chord(key) => Some(key.clone()),
            KeyEvent::HoldDown(side) => Some(Key::Hold((*side).into())),
            KeyEvent::Escape => Key::parse("escape").ok(),
            KeyEvent::Return => Key::parse("return").ok(),
            _ => None,
        };
        let Some(key) = key else {
            return;
        };
        let Some(mut model) = self.settings_win.as_ref().map(|handle| handle.last.clone()) else {
            self.end_capture();
            return;
        };
        self.log(&format!("keybinding recorded: {}", key.file()));
        let outcome = feed_recorded_key(&mut model, key);
        let finished = model.recording.is_none();
        let saved = matches!(outcome, RecordOutcome::Saved { .. });
        let theme = self.ui_theme(cx);
        if let Some(handle) = self.settings_win.as_mut() {
            handle.set_model(cx, model, theme);
        }
        if finished {
            self.end_capture();
        }
        if saved {
            self.persist_keybindings(cx);
        }
    }

    /// Apply `f` to the showing Settings model and notify the view.
    fn update_settings_model(&mut self, cx: &mut App, f: impl FnOnce(&mut SettingsModel)) {
        let Some(last) = self.settings_win.as_ref().map(|handle| handle.last.clone()) else {
            return;
        };
        let mut model = last;
        f(&mut model);
        let theme = self.ui_theme(cx);
        if let Some(handle) = self.settings_win.as_mut() {
            handle.set_model(cx, model, theme);
        }
    }

    /// Write one control to its file atomically; hot reload applies it. A
    /// failed write keeps the last good file and shows the message.
    fn write_setting(
        &mut self,
        cx: &mut App,
        file: &'static str,
        key: &str,
        value: serde_json::Value,
    ) {
        let path = match ConfigDir::resolve().map(|dir| match file {
            "settings" => dir.settings_path(),
            "theme" => dir.theme_path(),
            _ => dir.settings_path(),
        }) {
            Ok(path) => path,
            Err(e) => {
                self.note_config_error(cx, &format!("{file}: {e:#} · using last good config"));
                return;
            }
        };
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) => {
                self.note_config_error(cx, &format!("{file}: {e:#} · using last good config"));
                return;
            }
        };
        let mut doc: serde_json::Value = match serde_json::from_str(&text) {
            Ok(doc) => doc,
            Err(e) => {
                self.note_config_error(cx, &format!("{file}: {e:#} · using last good config"));
                return;
            }
        };
        if let Err(message) = set_json_key(&mut doc, key, value) {
            self.note_config_error(cx, &format!("{file}: {message} · using last good config"));
            return;
        }
        let pretty = serde_json::to_string_pretty(&doc)
            .map(|text| format!("{text}\n"))
            .unwrap_or(text);
        if let Err(e) = settings::write_atomic(&path, &pretty) {
            self.note_config_error(cx, &format!("{file}: {e:#} · using last good config"));
            return;
        }
        self.log(&format!("settings wrote {file} {key}"));
    }

    /// Remove an installed model file (refuses while downloading).
    fn remove_model(&mut self, file_id: &str) {
        if let Some(active) = self
            .download
            .as_ref()
            .filter(|active| active.model_id == file_id)
        {
            let notice = if active.cancelled() {
                "Can't remove while the download is cancelling. Wait for it to stop."
            } else {
                "Can't remove while the model downloads. Cancel the download first."
            };
            self.log(&format!(
                "remove {file_id}: download running, cancel it first"
            ));
            self.remove_notices
                .insert(file_id.to_string(), notice.into());
            return;
        }
        let outcome = jisuno_asr::setup::Model::parse(file_id)
            .and_then(|model| jisuno_asr::setup::remove(&model));
        match outcome {
            Ok(()) => {
                self.remove_notices.remove(file_id);
                self.model_present = self.model_files_present();
                self.log(&format!("remove {file_id}: removed"));
            }
            Err(e) => {
                self.log(&format!("remove {file_id}: {e:#}"));
                self.remove_notices
                    .insert(file_id.to_string(), format!("Remove failed: {e}"));
            }
        }
    }

    /// Open one config file in its default editor.
    fn open_config_file(&self, name: &'static str) {
        let path = ConfigDir::resolve().map(|dir| match name {
            "settings.json" => dir.settings_path(),
            "keybindings.json" => dir.keybindings_path(),
            "theme.json" => dir.theme_path(),
            "voice-control-config.json" => dir.voice_control_path(),
            _ => dir.settings_path(),
        });
        match path {
            Ok(path) => {
                if let Err(e) = std::process::Command::new("open").arg(&path).status() {
                    self.log(&format!("open {name}: {e:#}"));
                }
            }
            Err(e) => self.log(&format!("open {name}: {e:#}")),
        }
    }

    /// Linux: write the bindings file with the `setup hyprland` generator
    /// (`jisuno.conf`, or `shortcuts.lua` on Omarchy). The Welcome and
    /// Keybindings windows show the result on their next refresh.
    fn write_hyprland_config_file(&self) {
        match crate::cli::write_hyprland_config() {
            Ok((path, _)) => self.log(&format!("wrote {}", path.display())),
            Err(e) => self.log(&format!("write hyprland config: {e:#}")),
        }
    }

    /// Write the Keybindings pane rows back to `keybindings.json`
    /// atomically; hot reload applies them.
    fn persist_keybindings(&mut self, cx: &mut App) {
        let Some(handle) = &self.settings_win else {
            return;
        };
        let text = keybindings_file_text(&handle.last.bindings());
        let path = ConfigDir::resolve().map(|dir| dir.keybindings_path());
        match path {
            Ok(path) => {
                if let Err(e) = settings::write_atomic(&path, &text) {
                    self.note_config_error(
                        cx,
                        &format!("keybindings.json: {e:#} · using last good config"),
                    );
                } else {
                    self.log("keybindings.json written from Settings");
                    self.restart_tap();
                }
            }
            Err(e) => self.note_config_error(
                cx,
                &format!("keybindings.json: {e:#} · using last good config"),
            ),
        }
    }

    /// `Set to default` for one command, with Replace semantics: clashing
    /// rows on other commands go `Not set`. Commands without a default
    /// binding (`model.unload`, `jisuno.menu`) end up unbound.
    fn reset_keybinding_to_default(&mut self, cx: &mut App, command: KeyCommand) {
        let defaults = jisuno_logic::keybindings::defaults();
        let wanted: Vec<jisuno_logic::keybindings::Binding> = defaults
            .bindings
            .into_iter()
            .filter(|binding| binding.command == command)
            .collect();
        self.update_settings_model(cx, |model| {
            for binding in &wanted {
                model.keybinding_rows.retain(|row| {
                    !(row.command != binding.command
                        && row.key.as_ref() == Some(&binding.key)
                        && row.when == binding.when)
                });
            }
            model.keybinding_rows.retain(|row| row.command != command);
            for binding in wanted.clone() {
                model.keybinding_rows.push(KeybindingRow {
                    command: binding.command,
                    key: Some(binding.key),
                    when: binding.when,
                    hold: binding.hold,
                });
            }
            model.recording = None;
            model.pending_conflict = None;
            model.keybinding_error = None;
        });
    }

    /// Refresh the showing Settings window from live state (download
    /// progress, permission-free rows, hot-reloaded files). The selected
    /// pane and any in-progress recording survive.
    pub(crate) fn poll_settings(&mut self, cx: &mut App) {
        let Some(window) = self.settings_win.as_ref().map(|handle| handle.window) else {
            return;
        };
        // Closed at the window chrome: the handle is dead.
        if window.update(cx, |_, _, _| ()).is_err() {
            self.settings_win = None;
            self.end_capture();
            self.log("settings closed");
            return;
        }
        let keep = self.settings_win.as_ref().map(|handle| handle.last.clone());
        let fresh = self.settings_model(keep.as_ref());
        if Some(&fresh) != keep.as_ref() {
            let theme = self.ui_theme(cx);
            if let Some(handle) = self.settings_win.as_mut() {
                handle.set_model(cx, fresh, theme);
            }
        }
    }
}

/// Apply a shown conflict: the other command loses the key (Replace, §9).
/// The Model pane's cards, from the registry in `Model::all()` order: the
/// pinned download size and the licence badge of each model.
fn model_facts() -> Vec<ModelFacts> {
    jisuno_asr::setup::Model::all()
        .into_iter()
        .filter_map(|model| {
            Some(ModelFacts {
                id: ModelId::from_file_id(model.id())?,
                size_bytes: model.total_size(),
                licence: licence_badge(model.info().licence.name),
            })
        })
        .collect()
}

/// The short licence badge for a registry licence name (`NVIDIA OML`, `CC-BY-4.0`).
fn licence_badge(name: &str) -> String {
    match name {
        "NVIDIA Open Model License" => "NVIDIA OML".to_string(),
        other => other.to_string(),
    }
}

fn apply_pending_replace(model: &mut SettingsModel) {
    let (Some(recording), Some(pending)) =
        (model.recording.clone(), model.pending_conflict.clone())
    else {
        return;
    };
    model.keybinding_rows.retain(|row| {
        !(row.command != recording.command
            && row.key.as_ref() == Some(&pending.key)
            && row.when == pending.when)
    });
    if let Some(row) = model
        .keybinding_rows
        .iter_mut()
        .find(|row| row.command == recording.command && row.when == recording.when)
    {
        row.key = Some(pending.key.clone());
        row.hold = matches!(pending.key, jisuno_logic::keybindings::Key::Hold(_));
    }
    model.recording = None;
    model.pending_conflict = None;
    model.keybinding_error = None;
}

/// Serialize [`Keybindings`] in the `keybindings.json` shape (`§2`).
fn keybindings_file_text(bindings: &Keybindings) -> String {
    let rows: Vec<serde_json::Value> = bindings
        .bindings
        .iter()
        .map(|binding| {
            let mut row =
                serde_json::json!({"key": binding.key.file(), "command": binding.command.id()});
            if binding.hold {
                row["hold"] = true.into();
            }
            if let Some(when) = binding.when {
                row["when"] = when.as_str().into();
            }
            row
        })
        .collect();
    let doc = serde_json::json!({
        "$schema": "./schemas/keybindings.schema.json",
        "bindings": rows,
    });
    format!(
        "{}\n",
        serde_json::to_string_pretty(&doc).unwrap_or_else(|_| "{}".into())
    )
}

/// Installed input devices, system input first (Audio pane picker).
fn audio_input_devices() -> Vec<String> {
    // The Settings tick rebuilds the model every 20 ms; enumeration is slow,
    // so reuse one result for DEVICE_CACHE_MS.
    static CACHE: Mutex<Option<(Instant, Vec<String>)>> = Mutex::new(None);
    let mut cache = CACHE.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, devices)) = cache.as_ref() {
        if at.elapsed() < Duration::from_millis(DEVICE_CACHE_MS) {
            return devices.clone();
        }
    }
    let devices = enumerate_audio_inputs();
    *cache = Some((Instant::now(), devices.clone()));
    devices
}

fn enumerate_audio_inputs() -> Vec<String> {
    use cpal::traits::{DeviceTrait, HostTrait};
    let mut devices = vec!["system".to_string()];
    if let Ok(list) = cpal::default_host().input_devices() {
        for device in list {
            if let Ok(name) = device.name() {
                if !devices.contains(&name) {
                    devices.push(name);
                }
            }
        }
    }
    devices
}

/// The live Welcome window (first run) and its intent channel drain.
/// `last` mirrors the view's model so the tick can refresh it from live
/// state (permissions re-check every second via `poll_secure`).
pub(crate) struct WelcomeHandle {
    pub(crate) window: AnyWindowHandle,
    pub(crate) view: Entity<WelcomeRoot>,
    pub(crate) last: WelcomeModel,
}

impl WelcomeHandle {
    fn set_model(&mut self, cx: &mut App, model: WelcomeModel, theme: Theme) {
        self.last = model.clone();
        self.view.update(cx, |view, cx| {
            view.theme = theme;
            view.model = model;
            cx.notify();
        });
    }
}

/// The GPUI view: a rendered [`WelcomeModel`] plus the intent callback.
pub(crate) struct WelcomeRoot {
    model: WelcomeModel,
    theme: Theme,
    emit: WelcomeEmit,
}

impl Render for WelcomeRoot {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        welcome_view(&self.model, &self.theme, self.emit.clone())
    }
}

impl AppState {
    /// Open Welcome, or bring it to the front if it is already open.
    /// First run opens it automatically; the fallback menu re-opens it.
    pub(crate) fn open_welcome(&mut self, cx: &mut App) {
        if let Some(handle) = &self.welcome_win {
            let _ = handle.window.update(cx, |_, window, _| {
                window.activate_window();
            });
            self.log("welcome already open (focused)");
            return;
        }
        let model = self.welcome_model();
        let win_h = model.window_height();
        let theme = self.ui_theme(cx);
        let sender = self.welcome_tx.clone();
        let emit: WelcomeEmit = std::rc::Rc::new(
            move |intent: WelcomeIntent, _window: &mut Window, _cx: &mut App| {
                let _ = sender.send(intent);
            },
        );
        let model_open = model.clone();
        let emit_open = emit.clone();
        let screen = Self::display_metrics(cx);
        let win_w = 540.0f32;
        let win_bounds = Bounds {
            origin: Point {
                x: px(((screen.width - f64::from(win_w)) / 2.0).max(0.0) as f32),
                y: px((screen.usable_top
                    + ((screen.height - screen.usable_top - f64::from(win_h)) / 2.0))
                    .max(screen.usable_top) as f32),
            },
            size: size(px(win_w), px(win_h)),
        };
        match cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(win_bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("Welcome to Jisuno".into()),
                    ..Default::default()
                }),
                focus: true,
                show: true,
                app_id: Some("jisuno".into()),
                ..Default::default()
            },
            |_, cx| {
                cx.new(|_| WelcomeRoot {
                    model: model_open,
                    theme,
                    emit: emit_open,
                })
            },
        ) {
            Ok(handle) => {
                self.log("welcome open");
                self.welcome_win = Some(WelcomeHandle {
                    window: handle.into(),
                    view: handle
                        .update(cx, |_, _, cx| cx.entity())
                        .expect("welcome window just opened"),
                    last: model,
                });
            }
            Err(e) => self.log(&format!("welcome open failed: {e:#}")),
        }
    }

    /// Build the [`WelcomeModel`] from live state (§6).
    pub(crate) fn welcome_model(&self) -> WelcomeModel {
        let platform = Platform::current();
        WelcomeModel {
            platform,
            allowed: self.perm_granted,
            linux: if platform == Platform::Linux {
                linux_welcome_steps(self.perm_granted)
            } else {
                LinuxSteps::default()
            },
            files_written: true,
            config_path: Self::config_display(),
            model_present: self.model_present,
            download: self.download.as_ref().map(|active| {
                let total_mb = download_total_mb(&active.model_id);
                DownloadProgress {
                    percent: active.percent,
                    downloaded_mb: active.percent * total_mb / 100,
                    total_mb,
                }
            }),
            download_failed: self
                .download_errors
                .get(model_id_part(&self.model_name))
                .cloned(),
        }
    }

    /// Display form of the config dir, with `~` for `$HOME` and a
    /// trailing slash (e.g. `~/.config/jisuno/`).
    fn config_display() -> String {
        let root = ConfigDir::resolve().map(|d| d.root().to_path_buf());
        let mut text = match root {
            Ok(d) => {
                let under_home = std::env::var_os("HOME")
                    .and_then(|h| d.strip_prefix(h).ok().map(|r| r.to_path_buf()));
                match under_home {
                    Some(rel) => format!("~/{}", rel.display()),
                    None => d.display().to_string(),
                }
            }
            Err(_) => "~/.config/jisuno".to_string(),
        };
        if !text.ends_with('/') {
            text.push('/');
        }
        text
    }

    /// Drain Welcome button clicks.
    pub(crate) fn drain_welcome(&mut self, cx: &mut App) {
        let mut intents = Vec::new();
        while let Ok(intent) = self.welcome_rx.try_recv() {
            intents.push(intent);
        }
        for intent in intents {
            self.log(&format!("welcome intent: {intent:?}"));
            self.handle_welcome_intent(cx, intent);
        }
    }

    fn handle_welcome_intent(&mut self, cx: &mut App, intent: WelcomeIntent) {
        match intent {
            WelcomeIntent::OpenPermissionPane(kind) => {
                let platform = match kind {
                    PermissionKind::Microphone => PlatformPane::Microphone,
                    PermissionKind::Accessibility => PlatformPane::Accessibility,
                    PermissionKind::InputMonitoring => PlatformPane::InputMonitoring,
                };
                if let Err(e) = permissions::open_settings_pane(platform) {
                    self.log(&format!("open settings pane: {e:#}"));
                }
            }
            WelcomeIntent::DownloadModel => {
                self.start_download(model_id_part(&self.model_name).to_string())
            }
            WelcomeIntent::CopyText(text) => copy_to_clipboard(&text),
            WelcomeIntent::WriteHyprlandConfig => self.write_hyprland_config_file(),
            WelcomeIntent::Start => {
                // Remove the window, not just the handle: a dropped
                // handle leaks the live window (see close_popover).
                if let Some(handle) = self.welcome_win.take() {
                    let _ = handle.window.update(cx, |_, window, _| {
                        window.remove_window();
                    });
                }
                self.log("welcome dismissed (Start)");
            }
        }
    }

    /// Refresh the showing Welcome window (live permissions, download
    /// progress). Closed at the window chrome: the handle is dead.
    pub(crate) fn poll_welcome(&mut self, cx: &mut App) {
        let Some(window) = self.welcome_win.as_ref().map(|handle| handle.window) else {
            return;
        };
        if window.update(cx, |_, _, _| ()).is_err() {
            self.welcome_win = None;
            self.log("welcome closed");
            return;
        }
        let fresh = self.welcome_model();
        let stale = self.welcome_win.as_ref().map(|handle| handle.last.clone());
        if Some(&fresh) != stale.as_ref() {
            let theme = self.ui_theme(cx);
            if let Some(handle) = self.welcome_win.as_mut() {
                handle.set_model(cx, fresh, theme);
            }
        }
    }
}

/// Linux Welcome steps from the live checks. `allowed` is the
/// `perm_granted` triple: microphone, text insertion, hotkeys.
fn linux_welcome_steps(allowed: [bool; 3]) -> LinuxSteps {
    let facts = hyprland_conf_facts();
    LinuxSteps {
        microphone: allowed[0],
        text_insertion: allowed[1],
        hotkeys: allowed[2],
        hyprland: std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some(),
        conf_written: facts.written,
        source_line: facts.path.clone(),
        source_detail: facts.welcome_detail().to_string(),
        omarchy: facts.omarchy,
    }
}

/// Linux Hyprland facts feeding the Welcome Hotkeys step and the Settings
/// Keybindings pane: whether the bindings file exists, its path (`~` for
/// `$HOME`), and whether the Omarchy lua layout is in use. The path is
/// bare — the views add `source = ` on stock Hyprland; the old Omarchy
/// `(loads automatically; …)` suffix leaked into the Copy button. Empty
/// path when no path can be resolved.
#[derive(Debug, Clone, Default)]
struct HyprlandConfFacts {
    written: bool,
    path: String,
    omarchy: bool,
}

impl HyprlandConfFacts {
    /// The caption under the Welcome Hotkeys mono row.
    fn welcome_detail(&self) -> &'static str {
        if self.omarchy {
            if self.written {
                "Written. Reload Hyprland to pick up the binds."
            } else {
                "Write the config, then reload Hyprland."
            }
        } else if self.written {
            "Written. Add this line to hyprland.conf, then reload Hyprland."
        } else {
            "Add this line to hyprland.conf after writing the config."
        }
    }

    /// The caption under the Settings Keybindings mono row.
    fn settings_detail(&self) -> &'static str {
        if self.omarchy {
            "Omarchy loads this file when jisuno is the default dictation backend."
        } else {
            "Add this line to hyprland.conf. Jisuno does not edit it."
        }
    }
}

fn hyprland_conf_facts() -> HyprlandConfFacts {
    use jisuno_logic::hyprland::BindTarget;

    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let xdg = std::env::var_os("XDG_CONFIG_HOME").map(std::path::PathBuf::from);
    match crate::cli::hyprland_bind_target() {
        BindTarget::Conf => {
            let Ok(path) = crate::cli::hyprland_conf_path() else {
                return HyprlandConfFacts::default();
            };
            let shown = hyprland::tilde_path(&path, home.as_deref());
            HyprlandConfFacts {
                written: path.exists(),
                path: shown.display().to_string(),
                omarchy: false,
            }
        }
        BindTarget::ShortcutsLua => {
            let Some(path) = hyprland::shortcuts_lua_path(xdg.as_deref(), home.as_deref()) else {
                return HyprlandConfFacts {
                    omarchy: true,
                    ..HyprlandConfFacts::default()
                };
            };
            let shown = hyprland::tilde_path(&path, home.as_deref());
            HyprlandConfFacts {
                written: path.exists(),
                path: shown.display().to_string(),
                omarchy: true,
            }
        }
    }
}

/// Parsed bench numbers for the Performance pane (§5.2). `None` fields
/// show `not measured`; gated rows carry `· PASS` / `· FAIL`.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct BenchValues {
    pub(crate) keyup_5s_ms: Option<f64>,
    pub(crate) flush_ms: Option<f64>,
    pub(crate) decode_5s_ms: Option<f64>,
    pub(crate) decode_2s_ms: Option<f64>,
    pub(crate) decode_15s_ms: Option<f64>,
    pub(crate) cold_load_ms: Option<f64>,
    pub(crate) insert_ms: Option<f64>,
    pub(crate) rss_warm_bytes: Option<u64>,
    pub(crate) rss_unloaded_bytes: Option<u64>,
    pub(crate) wer_mean: Option<f64>,
}

/// Completion reports from the `jisuno-bench` child process.
pub(crate) enum BenchEvent {
    Done(String),
    Failed(String),
}

fn bench_cache_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME")
        .map(|home| std::path::PathBuf::from(home).join("Library/Caches/jisuno/bench"))
}

/// Read the newest `*.json` bench report from the cache dir, if any.
pub(crate) fn load_cached_bench() -> Option<BenchValues> {
    let dir = bench_cache_dir()?;
    let mut newest: Option<(std::time::SystemTime, std::path::PathBuf)> = None;
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
            continue;
        }
        let modified = entry.metadata().and_then(|meta| meta.modified()).ok()?;
        let replace = newest.as_ref().is_none_or(|(mtime, _)| modified > *mtime);
        if replace {
            newest = Some((modified, path));
        }
    }
    let (_, path) = newest?;
    parse_bench_report(&std::fs::read_to_string(path).ok()?)
}

fn parse_bench_report(text: &str) -> Option<BenchValues> {
    let doc: serde_json::Value = serde_json::from_str(text).ok()?;
    let median = |keys: &[&str]| -> Option<f64> {
        let mut node = &doc;
        for key in keys {
            node = node.get(*key)?;
        }
        node.get("median_ms")?.as_f64()
    };
    let bytes = |keys: &[&str]| -> Option<u64> {
        let mut node = &doc;
        for key in keys {
            node = node.get(*key)?;
        }
        node.as_u64()
    };
    Some(BenchValues {
        keyup_5s_ms: median(&["keyup_5s_ms"]),
        flush_ms: median(&["flush_ms"]),
        decode_5s_ms: median(&["decode_5s_ms"]),
        decode_2s_ms: median(&["decode_2s_ms"]),
        decode_15s_ms: median(&["decode_15s_ms"]),
        cold_load_ms: median(&["cold_load_ms"]),
        insert_ms: median(&["insert_ms"]),
        rss_warm_bytes: bytes(&["memory", "rss_warm_bytes"]),
        rss_unloaded_bytes: bytes(&["memory", "rss_unloaded_bytes"]),
        wer_mean: doc.get("wer_mean").and_then(|value| value.as_f64()),
    })
}

fn pass_fail(value: f64, target: f64) -> &'static str {
    if value <= target {
        "PASS"
    } else {
        "FAIL"
    }
}

fn ms_row(value: Option<f64>, target_ms: f64) -> Option<String> {
    value.map(|v| format!("{v:.0} ms · {}", pass_fail(v, target_ms)))
}

impl AppState {
    /// The Performance table: cached/measured numbers with PASS/FAIL on
    /// the gated rows (§5.2, targets from `jisuno.md` §6/§6.1).
    pub(crate) fn bench_perf_rows(&self) -> Vec<PerfRow> {
        let report = self.bench_report.clone().unwrap_or_default();
        let mut measured: [Option<String>; 12] = Default::default();
        measured[0] = ms_row(report.keyup_5s_ms, 150.0);
        measured[1] = ms_row(report.flush_ms, 15.0);
        measured[2] = ms_row(report.decode_5s_ms, 100.0);
        measured[4] = ms_row(report.insert_ms, 10.0);
        measured[6] = match (report.decode_2s_ms, report.decode_15s_ms) {
            (Some(two), Some(fifteen)) => Some(format!("{two:.0} / {fifteen:.0} ms")),
            (Some(two), None) => Some(format!("{two:.0} ms (2 s)")),
            (None, Some(fifteen)) => Some(format!("{fifteen:.0} ms (15 s)")),
            (None, None) => None,
        };
        measured[7] = report
            .cold_load_ms
            .map(|v| format!("{:.2} s · {}", v / 1000.0, pass_fail(v, 1500.0)));
        measured[8] = report.rss_warm_bytes.map(|bytes| {
            let gb = bytes as f64 / 1e9;
            format!("{gb:.2} GB · {}", pass_fail(bytes as f64, 1.2e9))
        });
        measured[9] = report.rss_unloaded_bytes.map(|bytes| {
            let mb = bytes as f64 / 1e6;
            format!("{mb:.0} MB · {}", pass_fail(bytes as f64, 60e6))
        });
        measured[11] = report.wer_mean.map(|mean| format!("{mean:.3}"));
        if self.bench_report.is_none() {
            if let Some(error) = &self.bench_error {
                measured[0] = Some(error.clone());
            }
        }
        performance_rows(&measured)
    }

    /// Run `jisuno-bench --json` (the sibling binary) on a thread; the
    /// JSON lands in the cache dir and the pane picks it up. Without a
    /// sibling binary the pane says how to measure instead.
    pub(crate) fn run_bench(&mut self) {
        if self.bench_running {
            self.log("benchmark already running");
            return;
        }
        self.bench_running = true;
        self.bench_error = None;
        let tx = self.bench_tx.clone();
        let model = model_id_part(&self.model_name).to_string();
        std::thread::spawn(move || {
            let sibling = std::env::current_exe()
                .ok()
                .and_then(|exe| exe.parent().map(|dir| dir.join("jisuno-bench")))
                .filter(|path| path.is_file());
            let Some(path) = sibling else {
                let _ = tx.send(BenchEvent::Failed(
                    "Run `jisuno-bench --json` to measure".into(),
                ));
                return;
            };
            let output = std::process::Command::new(&path)
                .arg("--json")
                .arg("--model")
                .arg(&model)
                .output();
            match output {
                Ok(out) if out.status.success() => {
                    let text = String::from_utf8_lossy(&out.stdout).into_owned();
                    if serde_json::from_str::<serde_json::Value>(&text).is_err() {
                        let _ = tx.send(BenchEvent::Failed("benchmark returned bad JSON".into()));
                        return;
                    }
                    if let Some(dir) = bench_cache_dir() {
                        let _ = std::fs::create_dir_all(&dir);
                        let epoch = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_secs())
                            .unwrap_or(0);
                        let _ = std::fs::write(dir.join(format!("{epoch}.json")), &text);
                    }
                    let _ = tx.send(BenchEvent::Done(text));
                }
                Ok(out) => {
                    let tail = String::from_utf8_lossy(&out.stderr)
                        .lines()
                        .last()
                        .unwrap_or("benchmark failed")
                        .to_string();
                    let _ = tx.send(BenchEvent::Failed(tail));
                }
                Err(e) => {
                    let _ = tx.send(BenchEvent::Failed(format!("benchmark failed: {e:#}")));
                }
            }
        });
    }

    /// Drain finished benchmark runs into the Performance pane state.
    pub(crate) fn drain_bench(&mut self) {
        let mut events = Vec::new();
        while let Ok(event) = self.bench_rx.try_recv() {
            events.push(event);
        }
        for event in events {
            match event {
                BenchEvent::Done(text) => {
                    self.bench_running = false;
                    match parse_bench_report(&text) {
                        Some(values) => {
                            self.bench_report = Some(values);
                            self.bench_error = None;
                            self.log("benchmark finished");
                        }
                        None => {
                            self.bench_error = Some("benchmark returned bad JSON".into());
                            self.log("benchmark returned bad JSON");
                        }
                    }
                }
                BenchEvent::Failed(error) => {
                    self.bench_running = false;
                    self.bench_error = Some(error.clone());
                    self.log(&format!("benchmark: {error}"));
                }
            }
        }
    }
}

/// Set a (possibly dotted, e.g. `hud.show_latency`) key on a JSON document.
/// Missing or `null` parents are created as objects; a parent that is any
/// other non-object value is an error, and nothing is written.
fn set_json_key(
    doc: &mut serde_json::Value,
    key: &str,
    value: serde_json::Value,
) -> Result<(), String> {
    let mut node = doc;
    let mut parts = key.split('.').peekable();
    while let Some(part) = parts.next() {
        let object = node
            .as_object_mut()
            .ok_or_else(|| format!("`{key}`: `{part}` is not inside a JSON object"))?;
        if parts.peek().is_none() {
            object.insert(part.to_string(), value);
            return Ok(());
        }
        node = object.entry(part).or_insert_with(|| serde_json::json!({}));
        if node.is_null() {
            *node = serde_json::json!({});
        }
    }
    Ok(())
}

/// The download size of `model_id` in MB, from its pinned file sizes; the
/// Parakeet v3 figure when the id is unknown.
fn download_total_mb(model_id: &str) -> u32 {
    jisuno_asr::setup::Model::parse(model_id)
        .map(|model| {
            let bytes: u64 = model.specs().iter().map(|spec| spec.size).sum();
            u32::try_from(bytes / 1_000_000).unwrap_or(u32::MAX)
        })
        .unwrap_or(MODEL_TOTAL_MB)
}

#[cfg(test)]
mod tests {
    use super::{
        download_total_mb, licence_badge, model_facts, set_json_key, toggle_follows_focus_close,
        POPOVER_RECLICK_MS,
    };
    use jisuno_ui::settings_model::{ModelFacts, ModelId};
    use serde_json::json;
    use std::time::{Duration, Instant};

    #[test]
    fn the_download_size_follows_the_model() {
        assert_eq!(download_total_mb("parakeet-tdt-0.6b-v3-int8"), 670);
        assert_eq!(
            download_total_mb("nemotron-speech-streaming-en-0.6b-int8"),
            1046
        );
        assert_eq!(
            download_total_mb("unknown"),
            jisuno_ui::welcome_model::MODEL_TOTAL_MB
        );
    }

    #[test]
    fn toggle_right_after_a_focus_close_is_the_same_click() {
        let closed = Instant::now();
        assert!(toggle_follows_focus_close(Some(closed), closed));
        assert!(toggle_follows_focus_close(
            Some(closed),
            closed + Duration::from_millis(POPOVER_RECLICK_MS - 50)
        ));
        assert!(!toggle_follows_focus_close(
            Some(closed),
            closed + Duration::from_millis(POPOVER_RECLICK_MS + 50)
        ));
        assert!(!toggle_follows_focus_close(None, closed));
    }

    #[test]
    fn model_cards_come_from_the_registry() {
        let facts = model_facts();
        let ids: Vec<ModelId> = facts.iter().map(|f| f.id).collect();
        assert_eq!(ids, ModelId::ALL);
        let nemotron = facts
            .iter()
            .find(|f| f.id == ModelId::NemotronStreamingInt8)
            .unwrap();
        assert_eq!(nemotron.licence, "NVIDIA OML");
        assert_eq!(
            nemotron.size_bytes,
            jisuno_asr::setup::Model::NemotronStreamingEnInt8.total_size()
        );
        assert_eq!(ModelFacts::sample(ModelId::V3).licence, "CC-BY-4.0");
    }

    #[test]
    fn licence_names_map_to_short_badges() {
        assert_eq!(licence_badge("NVIDIA Open Model License"), "NVIDIA OML");
        assert_eq!(licence_badge("CC-BY-4.0"), "CC-BY-4.0");
    }

    #[test]
    fn settings_latency_options_match_the_registry() {
        let streaming = jisuno_asr::setup::Model::NemotronStreamingEnInt8
            .info()
            .streaming;
        let jisuno_asr::transcribe::Streaming::CacheAware {
            latencies_ms,
            default_ms,
        } = streaming
        else {
            panic!("nemotron must be cache-aware");
        };
        assert_eq!(
            latencies_ms,
            jisuno_ui::settings_model::NEMOTRON_LATENCIES_MS
        );
        assert_eq!(default_ms, 560);
        assert_eq!(
            jisuno_logic::settings::MODEL_LATENCIES_MS,
            jisuno_ui::settings_model::NEMOTRON_LATENCIES_MS
        );
    }

    #[test]
    fn sets_top_and_dotted_keys_creating_parents() {
        let mut doc = json!({ "a": 1 });
        set_json_key(&mut doc, "a", json!(2)).unwrap();
        set_json_key(&mut doc, "hud.show_latency", json!(true)).unwrap();
        set_json_key(&mut doc, "hud.style", json!("x")).unwrap();
        assert_eq!(
            doc,
            json!({ "a": 2, "hud": { "show_latency": true, "style": "x" } })
        );
    }

    #[test]
    fn null_parent_becomes_object() {
        let mut doc = json!({ "hud": null });
        set_json_key(&mut doc, "hud.style", json!("x")).unwrap();
        assert_eq!(doc, json!({ "hud": { "style": "x" } }));
    }

    #[test]
    fn non_object_roots_and_parents_are_errors() {
        let mut root = json!([1, 2]);
        assert!(set_json_key(&mut root, "a", json!(1)).is_err());
        assert_eq!(root, json!([1, 2]));

        let mut parent = json!({ "hud": 5 });
        assert!(set_json_key(&mut parent, "hud.style", json!("x")).is_err());
        assert_eq!(parent, json!({ "hud": 5 }));
    }
}
