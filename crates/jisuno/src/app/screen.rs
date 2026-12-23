//! The windows: the panel, Setup and Settings all draw a model and send back
//! what the user did. The tick builds new models from live state and performs
//! the intents, so no view holds app state.

use std::rc::Rc;
use std::sync::mpsc;

use gpui::{
    prelude::*, px, size, App, Bounds, Context, Div, FocusHandle, KeyDownEvent, Point,
    TitlebarOptions, Window, WindowBounds, WindowHandle, WindowOptions,
};
use jisuno_ui::tokens::{Theme, REM_PX};

use super::state::AppState;

/// How a view reports an intent.
pub(crate) type Emit<I> = Rc<dyn Fn(I, &mut Window, &mut App)>;

/// A model that can be drawn.
pub(crate) trait Screen: PartialEq + 'static {
    type Intent: Send + 'static;

    fn draw(&self, theme: &Theme, emit: Emit<Self::Intent>) -> Div;

    /// Scales every length (the views use rems).
    fn zoom(&self) -> f32 {
        1.0
    }

    /// A key press in the window.
    fn on_key(&self, _event: &KeyDownEvent) -> Option<Self::Intent> {
        None
    }
}

/// The GPUI view of a [`Screen`].
pub(crate) struct ScreenView<S: Screen> {
    model: S,
    theme: Theme,
    emit: Emit<S::Intent>,
    focus: FocusHandle,
}

impl<S: Screen> Render for ScreenView<S> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_rem_size(px(REM_PX * self.model.zoom()));
        gpui::div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                if let Some(intent) = view.model.on_key(event) {
                    (view.emit)(intent, window, cx);
                }
            }))
            .child(self.model.draw(&self.theme, self.emit.clone()))
    }
}

/// An open window that draws a [`Screen`].
pub(crate) struct ScreenWindow<S: Screen> {
    window: WindowHandle<ScreenView<S>>,
}

impl<S: Screen> ScreenWindow<S> {
    /// Open a window with the keyboard in it. Intents go to `tx`.
    pub(crate) fn open(
        cx: &mut App,
        options: WindowOptions,
        model: S,
        theme: Theme,
        tx: mpsc::Sender<S::Intent>,
    ) -> anyhow::Result<Self> {
        let window = cx.open_window(options, |window, cx| {
            cx.new(|cx| {
                let focus = cx.focus_handle();
                window.focus(&focus, cx);
                ScreenView {
                    model,
                    theme,
                    emit: Rc::new(move |intent, _, _| {
                        let _ = tx.send(intent);
                    }),
                    focus,
                }
            })
        })?;
        Ok(Self { window })
    }

    /// Draw `model`, when it differs. False once the window is closed.
    pub(crate) fn show(&self, cx: &mut App, model: S, theme: Theme) -> bool {
        self.window
            .update(cx, |view, _, cx| {
                if view.model != model || view.theme != theme {
                    view.model = model;
                    view.theme = theme;
                    cx.notify();
                }
            })
            .is_ok()
    }

    /// Take the system frame and shadow off a pop-up.
    #[cfg(target_os = "macos")]
    pub(crate) fn strip_frame(&self, cx: &mut App) {
        let _ = self.window.update(cx, |_, window, _| {
            jisuno_ui::hud_window::strip_window_frame(window);
        });
    }

    /// The window has the keyboard.
    pub(crate) fn is_active(&self, cx: &mut App) -> bool {
        self.window
            .update(cx, |_, window, _| window.is_window_active())
            .unwrap_or(false)
    }

    pub(crate) fn activate(&self, cx: &mut App) {
        let _ = self
            .window
            .update(cx, |_, window, _| window.activate_window());
    }

    /// Dropping the handle alone would leave the window open.
    pub(crate) fn close(self, cx: &mut App) {
        let _ = self
            .window
            .update(cx, |_, window, _| window.remove_window());
    }
}

/// Options for a normal window in the middle of the screen.
pub(crate) fn window_options(
    cx: &App,
    title: &'static str,
    width: f32,
    height: f32,
) -> WindowOptions {
    let screen = AppState::display_metrics(cx);
    let left = ((screen.width as f32 - width) / 2.0).max(0.0);
    let free = screen.height - screen.usable_top;
    let top = screen.usable_top as f32 + ((free as f32 - height) / 2.0).max(0.0);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: Point {
                x: px(left),
                y: px(top),
            },
            size: size(px(width), px(height)),
        })),
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            ..Default::default()
        }),
        app_id: Some("jisuno".into()),
        ..Default::default()
    }
}

impl AppState {
    /// The look of the windows now: `theme.json`, following the system unless
    /// it says `fixed`.
    pub(crate) fn ui_theme(&self, cx: &App) -> Theme {
        let system_dark = matches!(
            cx.window_appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        );
        Theme::from_json(&self.theme, system_dark)
    }

    pub(crate) fn any_window_open(&self) -> bool {
        self.panel.is_some() || self.setup_win.is_some() || self.settings_win.is_some()
    }

    /// Bring an open window to the front.
    pub(crate) fn raise<S: Screen>(&self, cx: &mut App, window: &ScreenWindow<S>, title: &str) {
        window.activate(cx);
        // Hyprland ignores a client that activates itself.
        #[cfg(target_os = "linux")]
        {
            let pid = i32::try_from(std::process::id()).unwrap_or(-1);
            if let Err(e) = jisuno_platform::hyprctl::focus_own_window(pid, title) {
                self.log(&format!("{title} not focused: {e:#}"));
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = title;
    }

    /// Redraw the open windows from live state.
    pub(crate) fn refresh_windows(&mut self, cx: &mut App) {
        if !self.any_window_open() || self.windows_drawn_at.elapsed() < REDRAW_EVERY {
            return;
        }
        self.windows_drawn_at = std::time::Instant::now();
        self.refresh_panel(cx);
        self.refresh_setup(cx);
        self.refresh_settings(cx);
    }
}

/// How often the windows follow live state.
const REDRAW_EVERY: std::time::Duration = std::time::Duration::from_millis(50);

/// Copy text to the clipboard.
pub(crate) fn copy_to_clipboard(text: &str) {
    #[cfg(target_os = "linux")]
    {
        use jisuno_platform::hyprctl;
        // `wl-copy` stays behind to serve the selection, so it runs quiet.
        let copied = hyprctl::run_quiet(
            "wl-copy",
            &[],
            Some(text.as_bytes()),
            hyprctl::QUERY_TIMEOUT,
        );
        if let Err(e) = copied {
            eprintln!("jisuno app: wl-copy failed: {e:#}");
        }
    }
    #[cfg(target_os = "macos")]
    {
        use std::io::Write as _;
        use std::process::{Command, Stdio};

        match Command::new("pbcopy").stdin(Stdio::piped()).spawn() {
            Ok(mut child) => {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(text.as_bytes());
                }
                std::thread::spawn(move || child.wait());
            }
            Err(e) => eprintln!("jisuno app: pbcopy failed: {e:#}"),
        }
    }
}

/// Open a file in the app the system uses for it.
pub(crate) fn open_file(path: &std::path::Path) -> std::io::Result<()> {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut child = std::process::Command::new(opener).arg(path).spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}
