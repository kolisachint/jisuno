//! The menu bar popover view (macOS and Linux): renders a [`PopoverModel`] at the
//! popover width (`POPOVER_W`, `app-ui.md` §4) with the shared Settings cards in
//! miniature (`spec-ui.md` B). System fonts (see `tokens::ui_font`), like the HUD.
//!
//! The view emits [`PopoverIntent`]s through the callback; the host performs
//! them and feeds updated models back.

use std::rc::Rc;

use gpui::{div, prelude::*, px, rgb, Div, FontWeight};

use crate::components::{
    badge, body, button, caption, card, group_label, key_cap, mic_orb, notice, status_dot,
    ButtonKind, Tap, Tone,
};
use crate::popover_model::{ModelPresence, PermissionPane, PopoverIntent, PopoverModel};
use crate::settings_model::{split_model_ref, with_latency};
use crate::tokens::{
    ui_font, Theme, BODY, CARD_RADIUS, CONTROL_MIN_H, POPOVER_ORB, POPOVER_PAD, POPOVER_W,
    RADIUS_CONTROL,
};
use jisuno_logic::keybindings::Platform;

/// Host callback: receives the intent plus the GPUI window/app so the
/// host can update its state (`entity.update(cx, …)`) and perform the
/// file/OS side of the intent.
pub type PopoverEmit = Rc<dyn Fn(PopoverIntent, &mut gpui::Window, &mut gpui::App)>;

/// Rows of a popover card are at least this high.
const ROW_MIN_H: f32 = 30.0;

fn emit_tap(on_intent: &PopoverEmit, intent: PopoverIntent) -> Tap {
    let on_intent = on_intent.clone();
    Rc::new(move |window: &mut gpui::Window, cx: &mut gpui::App| {
        on_intent(intent.clone(), window, cx);
    })
}

/// The tone name from [`ModelState::line`] as a [`Tone`].
fn tone_from(name: &str) -> Tone {
    match name {
        "ok" => Tone::Ok,
        "warning" => Tone::Warning,
        "caution" => Tone::Caution,
        _ => Tone::Soft,
    }
}

/// A popover group: small uppercase label over its card.
fn group(title: &str, rows: Vec<Div>, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(group_label(title, theme))
        .child(card(rows, theme))
}

/// A popover row that runs `tap` on click (none for a plain row): 30 pt high
/// minimum, 10 pt side padding, a hover wash when clickable.
fn prow(theme: &Theme, tap: Option<Tap>, child: Div) -> Div {
    let mut row = div()
        .flex()
        .items_center()
        .min_h(px(ROW_MIN_H))
        .px(px(10.0))
        .py(px(5.0))
        .child(child);
    if let Some(tap) = tap {
        let hover = crate::components::tinted(theme.palette.text, 0.05);
        row = row
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_mouse_down(
                gpui::MouseButton::Left,
                move |_, window: &mut gpui::Window, cx: &mut gpui::App| {
                    tap(window, cx);
                },
            );
    }
    row
}

/// A popover row: `min_h` 30, 10 pt side padding, content in a flex row.
fn line(child: Div) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .min_h(px(ROW_MIN_H))
        .px(px(10.0))
        .py(px(5.0))
        .child(child)
}

/// Render the popover. `on_intent` receives every interaction.
pub fn popover_view(model: &PopoverModel, theme: &Theme, on_intent: PopoverEmit) -> Div {
    let mut root = div()
        .w(px(POPOVER_W))
        .bg(rgb(theme.palette.popover))
        .rounded(px(CARD_RADIUS))
        .p(px(POPOVER_PAD + 2.0))
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(header(model, theme))
        .child(model_section(model, theme, &on_intent))
        .child(permissions_section(model, theme, &on_intent));
    if let Some(holder) = &model.secure_input_holder {
        root = root.child(notice(
            format!("Secure input on ({holder}) · keys paused"),
            Tone::Caution,
            theme,
        ));
    }
    root = root.child(recent_section(model, theme, &on_intent));
    root = root.child(footer(theme, &on_intent));
    if let Some(toast) = &model.toast {
        root = root.child(
            div()
                .rounded(px(RADIUS_CONTROL))
                .px(px(10.0))
                .py(px(6.0))
                .bg(rgb(theme.palette.chip))
                .border_1()
                .border_color(rgb(theme.palette.chip_line))
                .text_size(px(12.0))
                .font_family(ui_font())
                .text_color(rgb(theme.palette.text))
                .child(toast.clone()),
        );
    }
    root
}

fn header(model: &PopoverModel, theme: &Theme) -> Div {
    let (tone, line_copy) = model.model.line();
    div()
        .flex()
        .items_center()
        .gap(px(10.0))
        .px(px(6.0))
        .pt(px(4.0))
        .child(mic_orb(POPOVER_ORB))
        .child(
            div()
                .flex()
                .flex_col()
                .min_w(px(0.0))
                .flex_1()
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .font_family(ui_font())
                        .text_color(rgb(theme.palette.text))
                        .child("Jisuno"),
                )
                .child(caption(friendly_model_name(&model.model_name), theme))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .min_w(px(0.0))
                        .child(status_dot(tone_from(tone), theme))
                        .child(caption(line_copy, theme)),
                ),
        )
}

/// The display name for a `ModelRef` string (`parakeet-tdt-0.6b-v3-int8` →
/// `Parakeet TDT 0.6B v3`; `…int8@560` → `Nemotron Speech Streaming 0.6B · 560 ms`).
/// Unknown ids show as they are.
fn friendly_model_name(model_ref: &str) -> String {
    match split_model_ref(model_ref) {
        (Some(id), latency) => with_latency(id.name(), latency),
        (None, _) => model_ref.to_string(),
    }
}

fn model_section(model: &PopoverModel, theme: &Theme, on_intent: &PopoverEmit) -> Div {
    let (tone, state_copy) = model.model.line();
    let (intent, kind) = match &model.model.presence {
        ModelPresence::NotDownloaded => (Some(PopoverIntent::DownloadModel), ButtonKind::Primary),
        ModelPresence::Warm => (Some(PopoverIntent::UnloadModel), ButtonKind::Secondary),
        ModelPresence::Cold => (Some(PopoverIntent::WarmModel), ButtonKind::Secondary),
        ModelPresence::Downloading { .. } | ModelPresence::Cancelling | ModelPresence::Loading => {
            (None, ButtonKind::Secondary)
        }
    };
    // Busy (downloading, cancelling or loading): the label stays, the button is inert.
    let idle = model.model.action_enabled();
    let tap = intent
        .filter(|_| idle)
        .map(|intent| emit_tap(on_intent, intent));
    let mut action = div().flex().items_center().gap(px(6.0)).flex_shrink_0();
    if idle && model.model.action_label() == "Warm model" {
        action = action.child(key_cap("⌃⌥W", theme));
    }
    action = action.child(button(model.model.action_label(), kind, theme, idle, tap));
    let info = div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .min_w(px(0.0))
        .flex_1()
        .child(status_dot(tone_from(tone), theme))
        .child(
            div()
                .min_w(px(0.0))
                .text_size(px(BODY.size))
                .font_family(ui_font())
                .text_color(rgb(theme.palette.text))
                .child(state_copy),
        );
    group("Model", vec![line(info).child(action)], theme)
}

fn permissions_section(model: &PopoverModel, theme: &Theme, on_intent: &PopoverEmit) -> Div {
    let rows = model
        .permissions
        .rows()
        .into_iter()
        .map(|(pane, allowed)| permission_row(pane, allowed, theme, on_intent))
        .collect();
    group("Permissions", rows, theme)
}

fn permission_row(
    pane: PermissionPane,
    allowed: bool,
    theme: &Theme,
    on_intent: &PopoverEmit,
) -> Div {
    let name = div()
        .flex_1()
        .min_w(px(0.0))
        .truncate()
        .child(body(pane.name().to_string(), theme));
    if allowed {
        prow(
            theme,
            None,
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .w_full()
                .min_h(px(ROW_MIN_H))
                .child(name)
                .child(badge("Allowed", Tone::Ok, theme)),
        )
    } else {
        // No System Settings deep link on Linux: the row is inert (no tap,
        // no chevron), only the badge answers it.
        let link = pane.settings_link(Platform::current());
        let tap = link.map(|_| emit_tap(on_intent, PopoverIntent::OpenPermissionPane(pane)));
        let mut content = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .w_full()
            .min_h(px(ROW_MIN_H))
            .child(name)
            .child(badge("Not allowed", Tone::Warning, theme));
        if link.is_some() {
            content = content.child(
                div()
                    .text_size(px(BODY.size))
                    .text_color(rgb(theme.palette.soft))
                    .child("›"),
            );
        }
        prow(theme, tap, content)
    }
}

fn recent_section(model: &PopoverModel, theme: &Theme, on_intent: &PopoverEmit) -> Div {
    let rows = model.recent_rows();
    let mut items: Vec<Div> = Vec::new();
    if rows.is_empty() {
        items.push(line(caption("Nothing yet.".to_string(), theme)));
    }
    for (index, item) in rows.iter().enumerate() {
        let mut content = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .w_full()
            .min_h(px(CONTROL_MIN_H - 4.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .child(body(item.display_text(), theme)),
            );
        if let Some(tag) = item.tag() {
            let tone = if item.failed {
                Tone::Caution
            } else {
                Tone::Soft
            };
            content = content.child(badge(tag, tone, theme));
        }
        items.push(prow(
            theme,
            Some(emit_tap(on_intent, PopoverIntent::CopyRecent(index))),
            content,
        ));
    }
    let mut section = div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(group_label("Recent · memory only", theme));
    section = section.child(card(items, theme));
    section.child(caption(
        "Recent is kept in memory until you quit".to_string(),
        theme,
    ))
}

/// A footer row: the label plus an optional key hint. Linux shows the
/// Hyprland bind for Settings; Quit has no bind there, so no hint.
fn footer_row(
    label: &str,
    hint: Option<&str>,
    intent: PopoverIntent,
    theme: &Theme,
    on_intent: &PopoverEmit,
) -> Div {
    let mut row = div()
        .flex()
        .items_center()
        .w_full()
        .min_h(px(ROW_MIN_H))
        .child(div().flex_1().child(body(label.to_string(), theme)));
    if let Some(hint) = hint {
        row = row.child(key_cap(hint, theme));
    }
    prow(theme, Some(emit_tap(on_intent, intent)), row)
}

fn footer(theme: &Theme, on_intent: &PopoverEmit) -> Div {
    // The Settings bind is Ctrl+Alt+, on both platforms; only the label
    // differs (the Linux UI has no ⌃ glyph). Quit is unbound on Linux.
    let linux = Platform::current() == Platform::Linux;
    card(
        vec![
            footer_row(
                "Settings…",
                Some(if linux { "Ctrl+Alt+," } else { "⌃⌥," }),
                PopoverIntent::OpenSettings,
                theme,
                on_intent,
            ),
            footer_row(
                "Quit Jisuno",
                if linux { None } else { Some("⌘Q") },
                PopoverIntent::Quit,
                theme,
                on_intent,
            ),
        ],
        theme,
    )
}
