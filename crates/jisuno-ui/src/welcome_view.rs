//! The first-run Welcome window view (macOS and Linux): renders a [`WelcomeModel`]
//! at 540 x 580 (`app-ui.md` §6, `spec-ui.md` B): a hero, three numbered step
//! cards (permissions, speech model, try it) and the Start button bottom-right.
//! System fonts (see `tokens::ui_font`).
//!
//! The view emits [`WelcomeIntent`]s through the callback; the host checks
//! permissions live, runs the download and writes the config files.

use std::rc::Rc;

use gpui::{div, prelude::*, px, rgb, Div, FontWeight};

use crate::components::{
    badge, body, button, caption, card, key_cap, label, mic_orb, progress_bar, tinted, tone_color,
    ButtonKind, Tap, Tone,
};
use crate::tokens::{ui_font, Theme, DISPLAY, RADIUS_WINDOW, SECTION_GAP, WELCOME_H, WELCOME_W};
use crate::welcome_model::{
    PermissionKind, WelcomeIntent, WelcomeModel, PERMISSIONS, TRY_IT_KEY, TRY_IT_LEAD, TRY_IT_TAIL,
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
    let permission_rows: Vec<Div> = PERMISSIONS
        .iter()
        .enumerate()
        .map(|(index, kind)| permission_row(*kind, model.allowed[index], theme, &on_intent))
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
        model_rows(model, theme, &on_intent),
        theme,
    );

    let try_it = step(
        3,
        "Try it",
        false,
        Some("Text lands where your cursor is.".to_string()),
        vec![try_it_row(theme)],
        theme,
    );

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

    div()
        .w(px(WELCOME_W))
        .h(px(WELCOME_H))
        .bg(rgb(theme.palette.bg))
        .rounded(px(RADIUS_WINDOW))
        .px(px(24.0))
        .py(px(18.0))
        .flex()
        .flex_col()
        .gap(px(SECTION_GAP - 6.0))
        .child(hero(theme))
        .child(permissions)
        .child(speech)
        .child(try_it)
        .child(div().flex_1())
        .child(footer)
}

fn hero(theme: &Theme) -> Div {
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
                    "Hold a key, speak, let go. Three steps, then you're set.",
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
fn try_it_row(theme: &Theme) -> Div {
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
                .child(key_cap(TRY_IT_KEY, theme))
                .child(TRY_IT_TAIL),
        )
}
