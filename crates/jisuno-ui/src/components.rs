//! Shared widgets for the Settings, popover and Welcome views (`spec-ui.md` B):
//! cards and rows, toggles, segmented controls, steppers, buttons, badges,
//! status dots, key caps, notices and the violet orb. Views stay thin: they
//! pick a component and pass a [`Tap`] for the click.
//!
//! Colours come from [`Theme`] only; the alpha tints are the theme colours
//! with an alpha byte added (no new colours here).

use std::rc::Rc;

use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, rgb, rgba, App, Div, FontWeight, Rgba,
    Window,
};

use crate::tokens::{
    mono_font, ui_font, Theme, BADGE_H, BODY, CAPTION, CARD_RADIUS, CARD_ROW_MIN_H, CARD_ROW_PAD_X,
    CARD_ROW_PAD_Y, CONTROL_MIN_H, HUD_TOKENS, LABEL, MICRO, MONO, RADIUS_CONTROL, TOGGLE_H,
    TOGGLE_W,
};

/// A click handler for a control. Views build these from their emit callback.
pub type Tap = Rc<dyn Fn(&mut Window, &mut App)>;

/// Semantic tone for badges, dots and notices. Mapped to palette colours by
/// [`tone_color`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Ok,
    Warning,
    Caution,
    Accent,
    Soft,
}

/// Button emphasis: primary is the dictate fill, destructive uses the caution text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Destructive,
}

/// One segment of a [`segmented`] control.
pub struct Segment {
    pub label: String,
    pub selected: bool,
    pub tap: Option<Tap>,
}

impl Segment {
    pub fn new(label: impl Into<String>, selected: bool, tap: Option<Tap>) -> Self {
        Self {
            label: label.into(),
            selected,
            tap,
        }
    }
}

/// The text colour for a tone on this theme.
pub fn tone_color(theme: &Theme, tone: Tone) -> u32 {
    match tone {
        Tone::Ok => theme.palette.ok,
        Tone::Warning => theme.palette.warning,
        Tone::Caution => theme.palette.caution,
        Tone::Accent => theme.dictate_text,
        Tone::Soft => theme.palette.soft,
    }
}

/// `color` at `alpha` (0..=1), as an `Rgba` with the alpha byte set.
pub fn tinted(color: u32, alpha: f32) -> Rgba {
    let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u32;
    rgba((color << 8) | a)
}

/// Pointer-down adapter for a [`Tap`].
fn on_tap(tap: Tap) -> impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static {
    move |_, window: &mut Window, cx: &mut App| tap(window, cx)
}

/// Body text (BODY, hud-style text colour).
pub fn body(text: impl Into<String>, theme: &Theme) -> Div {
    div()
        .text_size(px(BODY.size))
        .font_family(ui_font())
        .text_color(rgb(theme.palette.text))
        .child(text.into())
}

/// Semibold label (LABEL weight) for titles inside rows and cards.
pub fn label(text: impl Into<String>, theme: &Theme) -> Div {
    div()
        .text_size(px(BODY.size))
        .font_weight(FontWeight::SEMIBOLD)
        .font_family(ui_font())
        .text_color(rgb(theme.palette.text))
        .child(text.into())
}

/// Secondary text (CAPTION, soft colour).
pub fn caption(text: impl Into<String>, theme: &Theme) -> Div {
    div()
        .text_size(px(CAPTION.size))
        .font_family(ui_font())
        .text_color(rgb(theme.palette.soft))
        .child(text.into())
}

/// Monospace text for values, paths and commands.
pub fn mono(text: impl Into<String>, theme: &Theme) -> Div {
    div()
        .text_size(px(MONO.size))
        .font_family(mono_font())
        .text_color(rgb(theme.palette.text))
        .child(text.into())
}

/// Small uppercase group label above a card (MICRO, soft).
pub fn group_label(text: &str, theme: &Theme) -> Div {
    div()
        .text_size(px(MICRO.size))
        .font_weight(FontWeight::MEDIUM)
        .font_family(ui_font())
        .text_color(rgb(theme.palette.soft))
        .child(text.to_uppercase())
}

/// A 1 px hairline in the border colour.
pub fn hairline(theme: &Theme) -> Div {
    div().h(px(1.0)).w_full().bg(rgb(theme.palette.border))
}

/// A section: group label, then the card. `rows` are the card's rows.
pub fn section(title: &str, rows: Vec<Div>, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(group_label(title, theme))
        .child(card(rows, theme))
}

/// A card: panel fill, 1 px border, radius 12, rows separated by hairlines.
pub fn card(rows: Vec<Div>, theme: &Theme) -> Div {
    let mut column = div()
        .flex()
        .flex_col()
        .w_full()
        .rounded(px(CARD_RADIUS))
        .bg(rgb(theme.palette.panel))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .overflow_hidden();
    let count = rows.len();
    for (index, row) in rows.into_iter().enumerate() {
        column = column.child(row);
        if index + 1 < count {
            column = column.child(hairline(theme));
        }
    }
    column
}

/// A card row: label and caption on the left, the control on the right.
pub fn card_row(title: &str, description: Option<&str>, control: Div, theme: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.0))
        .min_h(px(CARD_ROW_MIN_H))
        .px(px(CARD_ROW_PAD_X))
        .py(px(CARD_ROW_PAD_Y))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.0))
                .gap(px(2.0))
                .child(body(title.to_string(), theme))
                .children(description.map(|text| caption(text.to_string(), theme))),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_end()
                .flex_shrink_0()
                .child(control),
        )
}

/// A full-width row that runs a tap on click (device pickers, file rows).
pub fn tappable_row(theme: &Theme, tap: Option<Tap>, child: Div) -> Div {
    let mut row = div()
        .flex()
        .items_center()
        .min_h(px(CARD_ROW_MIN_H))
        .px(px(CARD_ROW_PAD_X))
        .py(px(CARD_ROW_PAD_Y));
    if let Some(tap) = tap {
        let hover = tinted(theme.palette.text, 0.05);
        row = row
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_mouse_down(gpui::MouseButton::Left, on_tap(tap));
    }
    row.child(child)
}

/// A status dot (8 pt) in a tone.
pub fn status_dot(tone: Tone, theme: &Theme) -> Div {
    div()
        .w(px(8.0))
        .h(px(8.0))
        .flex_shrink_0()
        .rounded_full()
        .bg(rgb(tone_color(theme, tone)))
}

/// A pill badge: tone text on a 16 % tone fill.
pub fn badge(text: impl Into<String>, tone: Tone, theme: &Theme) -> Div {
    let color = tone_color(theme, tone);
    div()
        .h(px(BADGE_H))
        .px(px(8.0))
        .flex()
        .items_center()
        .flex_shrink_0()
        .rounded_full()
        .bg(tinted(color, 0.16))
        .text_size(px(11.0))
        .font_weight(FontWeight::MEDIUM)
        .font_family(ui_font())
        .text_color(rgb(color))
        .child(text.into())
}

/// A neutral pill (model traits such as `Streaming`): chip fill, soft text.
pub fn tag(text: impl Into<String>, theme: &Theme) -> Div {
    div()
        .h(px(BADGE_H))
        .px(px(7.0))
        .flex()
        .items_center()
        .flex_shrink_0()
        .rounded_full()
        .border_1()
        .border_color(rgb(theme.palette.chip_line))
        .bg(rgb(theme.palette.chip))
        .text_size(px(11.0))
        .font_family(ui_font())
        .text_color(rgb(theme.palette.soft))
        .child(text.into())
}

/// A key cap (`⌃⌥,`): chip fill, chip line, radius 4, mono.
pub fn key_cap(text: impl Into<String>, theme: &Theme) -> Div {
    div()
        .min_h(px(18.0))
        .px(px(6.0))
        .flex()
        .items_center()
        .rounded(px(4.0))
        .border_1()
        .border_color(rgb(theme.palette.chip_line))
        .bg(rgb(theme.palette.chip))
        .text_size(px(11.0))
        .font_family(mono_font())
        .text_color(rgb(theme.palette.text))
        .child(text.into())
}

/// The on/off switch: 36 x 20, dictate fill when on, chip line when off.
pub fn toggle(on: bool, theme: &Theme, tap: Option<Tap>) -> Div {
    let knob = 16.0;
    let mut track = div()
        .w(px(TOGGLE_W))
        .h(px(TOGGLE_H))
        .flex()
        .items_center()
        .flex_shrink_0()
        .p(px((TOGGLE_H - knob) / 2.0))
        .rounded_full()
        .bg(rgb(if on {
            theme.dictate_fill
        } else {
            theme.palette.chip_line
        }));
    track = if on {
        track.justify_end()
    } else {
        track.justify_start()
    };
    track = track.child(
        div()
            .w(px(knob))
            .h(px(knob))
            .rounded_full()
            .bg(rgb(0xffffff)),
    );
    if let Some(tap) = tap {
        track = track
            .cursor_pointer()
            .on_mouse_down(gpui::MouseButton::Left, on_tap(tap));
    }
    track
}

/// A segmented control: a chip track with raised segments; the selected one
/// has a panel fill, a border and dictate text.
pub fn segmented(segments: Vec<Segment>, theme: &Theme) -> Div {
    let mut track = div()
        .flex()
        .flex_row()
        .flex_shrink_0()
        .items_center()
        .gap(px(2.0))
        .p(px(2.0))
        .rounded(px(RADIUS_CONTROL + 2.0))
        .bg(rgb(theme.palette.chip))
        .border_1()
        .border_color(rgb(theme.palette.chip_line));
    for segment in segments {
        let mut item = div()
            .min_h(px(CONTROL_MIN_H - 6.0))
            .px(px(10.0))
            .flex()
            .items_center()
            .rounded(px(RADIUS_CONTROL))
            .text_size(px(BODY.size))
            .font_family(ui_font());
        if segment.selected {
            item = item
                .bg(rgb(theme.palette.bg))
                .border_1()
                .border_color(rgb(theme.palette.border))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme.dictate_text));
        } else {
            item = item.text_color(rgb(theme.palette.soft));
            if let Some(tap) = segment.tap {
                item = item
                    .cursor_pointer()
                    .on_mouse_down(gpui::MouseButton::Left, on_tap(tap));
            }
        }
        track = track.child(item.child(segment.label));
    }
    track
}

/// A compact stepper: `−  value  +`. A missing tap disables that side.
pub fn stepper(value: impl Into<String>, theme: &Theme, dec: Option<Tap>, inc: Option<Tap>) -> Div {
    div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .rounded(px(RADIUS_CONTROL))
        .border_1()
        .border_color(rgb(theme.palette.chip_line))
        .overflow_hidden()
        .child(step_button("−", theme, dec))
        .child(
            div()
                .min_w(px(64.0))
                .h(px(CONTROL_MIN_H))
                .px(px(8.0))
                .flex()
                .items_center()
                .justify_center()
                .bg(rgb(theme.palette.bg))
                .text_size(px(MONO.size))
                .font_family(mono_font())
                .text_color(rgb(theme.palette.text))
                .child(value.into()),
        )
        .child(step_button("+", theme, inc))
}

fn step_button(glyph: &str, theme: &Theme, tap: Option<Tap>) -> Div {
    let enabled = tap.is_some();
    let mut button = div()
        .w(px(CONTROL_MIN_H))
        .h(px(CONTROL_MIN_H))
        .flex()
        .items_center()
        .justify_center()
        .bg(rgb(theme.palette.chip))
        .text_size(px(LABEL.size))
        .font_family(ui_font())
        .text_color(rgb(if enabled {
            theme.palette.text
        } else {
            theme.palette.soft
        }))
        .child(glyph.to_string());
    if let Some(tap) = tap {
        button = button
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme.palette.selected)))
            .on_mouse_down(gpui::MouseButton::Left, on_tap(tap));
    }
    button
}

/// A select-like button: the value, then a down chevron.
pub fn select_button(value: impl Into<String>, theme: &Theme, tap: Option<Tap>) -> Div {
    let mut button = div()
        .min_h(px(CONTROL_MIN_H))
        .px(px(10.0))
        .flex()
        .items_center()
        .gap(px(8.0))
        .rounded(px(RADIUS_CONTROL))
        .border_1()
        .border_color(rgb(theme.palette.chip_line))
        .bg(rgb(theme.palette.chip))
        .text_size(px(LABEL.size))
        .font_family(ui_font())
        .text_color(rgb(theme.palette.text))
        .child(value.into())
        .child(
            div()
                .text_size(px(CAPTION.size))
                .text_color(rgb(theme.palette.soft))
                .child("▾"),
        );
    if let Some(tap) = tap {
        button = button
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme.palette.selected)))
            .on_mouse_down(gpui::MouseButton::Left, on_tap(tap));
    }
    button
}

/// A button. Disabled buttons keep their look at reduced opacity and take no taps.
pub fn button(
    text: impl Into<String>,
    kind: ButtonKind,
    theme: &Theme,
    enabled: bool,
    tap: Option<Tap>,
) -> Div {
    let mut button = div()
        .min_h(px(CONTROL_MIN_H))
        .px(px(12.0))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .rounded(px(RADIUS_CONTROL))
        .text_size(px(LABEL.size))
        .font_weight(FontWeight::MEDIUM)
        .font_family(ui_font());
    match kind {
        ButtonKind::Primary => {
            button = button
                .bg(rgb(theme.dictate_fill))
                .text_color(rgb(theme.button_label));
        }
        ButtonKind::Secondary => {
            button = button
                .bg(rgb(theme.palette.chip))
                .border_1()
                .border_color(rgb(theme.palette.chip_line))
                .text_color(rgb(theme.palette.text));
        }
        ButtonKind::Destructive => {
            button = button
                .bg(rgb(theme.palette.chip))
                .border_1()
                .border_color(rgb(theme.palette.chip_line))
                .text_color(rgb(theme.palette.caution));
        }
    }
    if !enabled {
        return button.opacity(0.45).child(text.into());
    }
    if let Some(tap) = tap {
        button = button
            .cursor_pointer()
            .hover(|s| s.opacity(0.88))
            .on_mouse_down(gpui::MouseButton::Left, on_tap(tap));
    }
    button.child(text.into())
}

/// A notice box: tone text on a 10 % tone fill.
pub fn notice(text: impl Into<String>, tone: Tone, theme: &Theme) -> Div {
    let color = tone_color(theme, tone);
    div()
        .rounded(px(RADIUS_CONTROL))
        .px(px(10.0))
        .py(px(8.0))
        .bg(tinted(color, 0.10))
        .text_size(px(CAPTION.size + 1.0))
        .font_family(ui_font())
        .text_color(rgb(color))
        .child(text.into())
}

/// A thin progress bar (3 pt) in the dictate fill over the chip track.
pub fn progress_bar(percent: u32, theme: &Theme) -> Div {
    div()
        .h(px(3.0))
        .w_full()
        .rounded_full()
        .bg(rgb(theme.palette.chip_line))
        .child(
            div()
                .h(px(3.0))
                .rounded_full()
                .bg(rgb(theme.dictate_fill))
                .w(gpui::DefiniteLength::Fraction(
                    f32::from(percent.min(100) as u16) / 100.0,
                )),
        )
}

/// The violet orb: a gradient disc with a white microphone glyph.
pub fn mic_orb(size: f32) -> Div {
    let capsule_w = size * 0.22;
    let capsule_h = size * 0.36;
    div()
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .rounded_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(size * 0.04))
        .bg(linear_gradient(
            135.0,
            linear_color_stop(rgb(HUD_TOKENS.dictate), 0.0),
            linear_color_stop(rgb(HUD_TOKENS.dictate_deep), 1.0),
        ))
        .child(
            div()
                .w(px(capsule_w))
                .h(px(capsule_h))
                .rounded_full()
                .bg(rgb(0xffffff)),
        )
        .child(
            div()
                .w(px(size * 0.36))
                .h(px(2.0))
                .rounded_full()
                .bg(rgb(0xffffff)),
        )
}

/// A sidebar or list glyph box (16 pt).
pub fn glyph(text: &str, color: u32) -> Div {
    div()
        .w(px(16.0))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .text_size(px(14.0))
        .font_family(ui_font())
        .text_color(rgb(color))
        .child(text.to_string())
}

/// A colour swatch (14 pt disc) for accent rows.
pub fn swatch(color: u32) -> Div {
    div().w(px(14.0)).h(px(14.0)).rounded_full().bg(rgb(color))
}

/// A page header: title (DISPLAY, semibold) and a one-line caption.
pub fn page_header(title: &str, subtitle: &str, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .pb(px(18.0))
        .child(
            div()
                .text_size(px(crate::tokens::DISPLAY.size))
                .font_weight(FontWeight::SEMIBOLD)
                .font_family(ui_font())
                .text_color(rgb(theme.palette.text))
                .child(title.to_string()),
        )
        .child(caption(subtitle.to_string(), theme))
}
