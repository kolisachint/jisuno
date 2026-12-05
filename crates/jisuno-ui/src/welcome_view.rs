//! The first-run Welcome window view (macOS and Linux): renders a [`WelcomeModel`]
//! (`app-ui.md` §6, `spec-ui.md` B): a hero, numbered step cards and the Start
//! button bottom-right. macOS has three steps (permissions, speech model, try
//! it), 540 x 580. Linux has five (microphone, text insertion, hotkeys, speech
//! model, try it), 540 x 720. System fonts (see `tokens::ui_font`).
//!
//! The view emits [`WelcomeIntent`]s through the callback; the host checks
//! permissions live, runs the download, writes the config files and the
//! Hyprland config, and copies text.

use std::rc::Rc;

use gpui::{div, prelude::*, px, rgb, Div, FontWeight};
use jisuno_logic::keybindings::Platform;

use crate::components::{
    badge, body, button, caption, card, key_cap, label, mic_orb, mono, progress_bar, tinted,
    tone_color, ButtonKind, Tap, Tone,
};
use crate::tokens::{ui_font, Theme, DISPLAY, RADIUS_WINDOW, SECTION_GAP, WELCOME_W};
use crate::welcome_model::{
    try_it_key, PermissionKind, WelcomeIntent, WelcomeModel, PERMISSIONS, TEXT_TOOLS_INSTALL,
    TRY_IT_LEAD, TRY_IT_TAIL,
};

/// Host callback: receives the intent plus the GPUI window/app so the
/// host can update its state (`entity.update(cx, …)`) and perform the
/// file/OS side of the intent.
pub type WelcomeEmit = Rc<dyn Fn(WelcomeIntent, &mut gpui::Window, &mut gpui::App)>;

/// A tap handler for plain buttons (no intent of its own).
pub type WelcomeTap = Tap;

fn emit_tap(on_intent: &WelcomeEmit, intent: WelcomeIntent) -> Tap {
    let on_intent = on_intent.clone();
    Rc::new(move |window: &mut gpui::Window, cx: &mut gpui::App| {
        on_intent(intent.clone(), window, cx);
    })
}

/// Render the Welcome window. `on_intent` receives every interaction.
pub fn welcome_view(model: &WelcomeModel, theme: &Theme, on_intent: WelcomeEmit) -> Div {
    let steps = match model.platform {
        Platform::MacOs => macos_steps(model, theme, &on_intent),
        Platform::Linux => linux_steps(model, theme, &on_intent),
    };

    let can_start = model.can_start();
    let footer = div()
        .flex()
        .items_center()
        .justify_end()
        .gap(px(12.0))
        .children(model.start_hint().map(|text| caption(text, theme)))
        .child(button(
            "Start Jisuno",
            ButtonKind::Primary,
            theme,
            can_start,
            can_start.then(|| emit_tap(&on_intent, WelcomeIntent::Start)),
        ));

    let mut body = div()
        .w(px(WELCOME_W))
        .h(px(model.window_height()))
        .bg(rgb(theme.palette.bg))
        .rounded(px(RADIUS_WINDOW))
        .px(px(24.0))
        .py(px(18.0))
        .flex()
        .flex_col()
        .gap(px(SECTION_GAP - 6.0))
        .child(hero(theme, model.platform));
    for step in steps {
        body = body.child(step);
    }
    body.child(div().flex_1()).child(footer)
}

/// macOS steps: permissions, speech model, try it.
fn macos_steps(model: &WelcomeModel, theme: &Theme, on_intent: &WelcomeEmit) -> Vec<Div> {
    let permission_rows: Vec<Div> = PERMISSIONS
        .iter()
        .enumerate()
        .map(|(index, kind)| permission_row(*kind, model.allowed[index], theme, on_intent))
        .collect();
    let config = if model.files_written {
        format!("Config written to {}", model.config_path)
    } else {
        format!("Writing config to {}…", model.config_path)
    };
    let permissions = step(
        1,
        "Permissions",
        model.can_start(),
        Some(config),
        permission_rows,
        theme,
    );

    let speech = step(
        2,
        "Speech model",
        model.model_present,
        None,
        model_rows(model, theme, on_intent),
        theme,
    );

    let try_it = step(
        3,
        "Try it",
        false,
        Some("Text lands where your cursor is.".to_string()),
        vec![try_it_row(theme, try_it_key(Platform::MacOs))],
        theme,
    );
    vec![permissions, speech, try_it]
}

/// Linux steps: microphone, text insertion, hotkeys, speech model, try it.
fn linux_steps(model: &WelcomeModel, theme: &Theme, on_intent: &WelcomeEmit) -> Vec<Div> {
    let steps = &model.linux;

    let mic_control = if steps.microphone {
        badge("Allowed", Tone::Ok, theme)
    } else {
        badge("No input device", Tone::Warning, theme)
    };
    let microphone = step(
        1,
        "Microphone",
        steps.microphone,
        None,
        vec![dense_row(
            "Input device",
            "Records only while you hold a key.",
            mic_control,
            theme,
        )],
        theme,
    );

    let text_control = if steps.text_insertion {
        badge("Allowed", Tone::Ok, theme)
    } else {
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(badge("Missing", Tone::Warning, theme))
            .child(button(
                "Copy",
                ButtonKind::Secondary,
                theme,
                true,
                Some(emit_tap(
                    on_intent,
                    WelcomeIntent::CopyText(TEXT_TOOLS_INSTALL.to_string()),
                )),
            ))
    };
    let text_detail = if steps.text_insertion {
        "Types the dictated text where your cursor is.".to_string()
    } else {
        format!("Install wtype: {TEXT_TOOLS_INSTALL}")
    };
    let text = step(
        2,
        "Text insertion",
        steps.text_insertion,
        None,
        vec![dense_row("wtype", &text_detail, text_control, theme)],
        theme,
    );

    let hotkeys_done = steps.hotkeys_done();
    let mut hotkey_rows = Vec::new();
    if steps.hotkeys {
        hotkey_rows.push(dense_row(
            "Hyprland binds",
            "The hold keys and the toggle run jisuno ctl.",
            badge("Allowed", Tone::Ok, theme),
            theme,
        ));
    } else if !steps.hyprland {
        hotkey_rows.push(dense_row(
            "Keys in your compositor",
            "Not Hyprland: bind the keys to jisuno ctl yourself.",
            badge("Not checked", Tone::Soft, theme),
            theme,
        ));
    } else {
        let write = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(badge("Missing", Tone::Warning, theme))
            .child(button(
                "Write Hyprland config",
                ButtonKind::Primary,
                theme,
                true,
                Some(emit_tap(on_intent, WelcomeIntent::WriteHyprlandConfig)),
            ));
        hotkey_rows.push(dense_row(
            "Hyprland binds",
            "Lets the hold keys work in every app.",
            write,
            theme,
        ));
        let detail = if steps.omarchy {
            if steps.conf_written {
                "Written. Reload Hyprland to pick up the binds."
            } else {
                "Write the config, then reload Hyprland."
            }
        } else if steps.conf_written {
            "Written. Add this line to hyprland.conf, then reload Hyprland."
        } else {
            "Add this line to hyprland.conf after writing the config."
        };
        hotkey_rows.push(source_row(&steps.source_line, detail, on_intent, theme));
    }
    let hotkeys = step(3, "Hotkeys", hotkeys_done, None, hotkey_rows, theme);

    let speech = step(
        4,
        "Speech model",
        model.model_present,
        None,
        model_rows(model, theme, on_intent),
        theme,
    );

    let try_it = step(
        5,
        "Try it",
        false,
        Some("Text lands where your cursor is.".to_string()),
        vec![try_it_row(theme, try_it_key(Platform::Linux))],
        theme,
    );
    vec![microphone, text, hotkeys, speech, try_it]
}

fn hero(theme: &Theme, platform: Platform) -> Div {
    let steps = match platform {
        Platform::MacOs => "Three steps, then you're set.",
        Platform::Linux => "Five steps, then you're set.",
    };
    div()
        .flex()
        .items_center()
        .gap(px(16.0))
        .child(mic_orb(44.0))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(DISPLAY.size))
                        .font_weight(FontWeight::SEMIBOLD)
                        .font_family(ui_font())
                        .text_color(rgb(theme.palette.text))
                        .child("Welcome to Jisuno"),
                )
                .child(caption(
                    format!("Hold a key, speak, let go. {steps}"),
                    theme,
                )),
        )
}

/// A numbered step card: a marker (the number, or a check when done), the
/// title, then the rows.
fn step(
    number: usize,
    title: &str,
    done: bool,
    aside: Option<String>,
    rows: Vec<Div>,
    theme: &Theme,
) -> Div {
    let marker = div()
        .w(px(22.0))
        .h(px(22.0))
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .rounded_full()
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .font_family(ui_font());
    let marker = if done {
        marker
            .bg(tinted(tone_color(theme, Tone::Ok), 0.16))
            .text_color(rgb(tone_color(theme, Tone::Ok)))
            .child("✓")
    } else {
        marker
            .bg(rgb(theme.palette.chip))
            .border_1()
            .border_color(rgb(theme.palette.chip_line))
            .text_color(rgb(theme.palette.soft))
            .child(number.to_string())
    };
    let mut header = div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .px(px(14.0))
        .py(px(7.0))
        .child(marker)
        .child(label(title, theme));
    if let Some(aside) = aside {
        header = header.child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .justify_end()
                .truncate()
                .child(caption(aside, theme)),
        );
    }
    let mut all = vec![header];
    all.extend(rows);
    card(all, theme).flex_shrink_0()
}

/// A permission row: title and reason, the control on the right, 8 pt padding.
fn dense_row(title: &str, description: &str, control: Div, theme: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(14.0))
        .px(px(14.0))
        .py(px(8.0))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.0))
                .child(body(title, theme))
                .child(caption(description, theme)),
        )
        .child(div().flex().items_center().flex_shrink_0().child(control))
}

/// The Linux source line row: the `source = …` line (monospace) with a Copy
/// button, and the state caption under it.
fn source_row(line: &str, detail: &str, on_intent: &WelcomeEmit, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .px(px(14.0))
        .pb(px(10.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(14.0))
                .child(mono(line.to_string(), theme))
                .child(button(
                    "Copy",
                    ButtonKind::Secondary,
                    theme,
                    true,
                    Some(emit_tap(
                        on_intent,
                        WelcomeIntent::CopyText(line.to_string()),
                    )),
                )),
        )
        .child(caption(detail, theme))
}

fn permission_row(
    kind: PermissionKind,
    allowed: bool,
    theme: &Theme,
    on_intent: &WelcomeEmit,
) -> Div {
    let control = if allowed {
        badge("Allowed", Tone::Ok, theme)
    } else {
        div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(badge("Not allowed", Tone::Warning, theme))
            .child(button(
                "Open System Settings",
                ButtonKind::Secondary,
                theme,
                true,
                Some(emit_tap(on_intent, WelcomeIntent::OpenPermissionPane(kind))),
            ))
    };
    dense_row(kind.name(), kind.reason(), control, theme)
}

/// The speech-model step: the download control or the Downloaded badge, the
/// progress bar while downloading, and the state line.
fn model_rows(model: &WelcomeModel, theme: &Theme, on_intent: &WelcomeEmit) -> Vec<Div> {
    let download_enabled = model.download.is_none() && !model.model_present;
    let control = if model.model_present {
        badge("Downloaded", Tone::Ok, theme)
    } else {
        button(
            "Download",
            ButtonKind::Primary,
            theme,
            download_enabled,
            download_enabled.then(|| emit_tap(on_intent, WelcomeIntent::DownloadModel)),
        )
    };
    let (_, line) = model.model_line();
    let description = match &model.download {
        Some(download) => download.line(),
        None => line,
    };
    let mut rows = vec![dense_row(
        "Parakeet TDT 0.6B v3, int8 · about 650 MB",
        &description,
        control,
        theme,
    )];
    if let Some(download) = &model.download {
        rows.push(
            div()
                .px(px(14.0))
                .pb(px(10.0))
                .child(progress_bar(download.percent, theme)),
        );
    }
    rows
}

/// The try-it row: the instruction with the hold key drawn as a key cap.
fn try_it_row(theme: &Theme, key: &str) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .px(px(14.0))
        .py(px(10.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(px(15.0))
                .font_weight(FontWeight::MEDIUM)
                .font_family(ui_font())
                .text_color(rgb(theme.palette.text))
                .child(TRY_IT_LEAD)
                .child(key_cap(key.to_string(), theme))
                .child(TRY_IT_TAIL),
        )
}
