//! The panel view (macOS and Linux): renders a [`PopoverModel`] at
//! [`POPOVER_W`].
//!
//! The view emits [`PopoverIntent`]s through the callback; the host performs
//! them and feeds updated models back.

use std::rc::Rc;

use gpui::{div, prelude::*, px, rgb, Div};

use crate::components::{
    badge, body, button, caption, card, check_mark, group_label, key_cap, label, mark_tile, notice,
    progress_bar, status_pill, tinted, title, word_text, ButtonKind, Tap, Tone,
};
use crate::hud_model::finished_spans;
use crate::icons::{icon, Icon};
use crate::popover_model::{PopoverIntent, PopoverModel, RecentItem};
use crate::status_model::{ModelAction, ModelPresence, NeedCard, System};
use crate::tokens::{
    ui_font, Theme, CARD_RADIUS, POPOVER_MARK, POPOVER_PAD, POPOVER_W, RADIUS_CONTROL,
    RADIUS_WINDOW,
};

/// Host callback: the intent plus the GPUI window and app.
pub type PopoverEmit = Rc<dyn Fn(PopoverIntent, &mut gpui::Window, &mut gpui::App)>;

/// Rows of a panel card are at least this high.
const ROW_MIN_H: f32 = 34.0;

fn emit_tap(on_intent: &PopoverEmit, intent: PopoverIntent) -> Tap {
    let on_intent = on_intent.clone();
    Rc::new(move |window, cx| on_intent(intent.clone(), window, cx))
}

/// Run `tap` on click, with a hover wash.
fn tappable(row: Div, theme: &Theme, tap: Tap) -> Div {
    let hover = tinted(theme.palette.text, 0.05);
    row.cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
            tap(window, cx)
        })
}

/// A panel row: content in a flex row, 12 pt side padding.
fn line() -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .min_h(px(ROW_MIN_H))
        .px(px(12.0))
        .py(px(6.0))
}

/// Text that takes the free width and ends in an ellipsis.
fn stretch(child: impl IntoElement) -> Div {
    div().flex_1().min_w(px(0.0)).truncate().child(child)
}

/// Render the panel. `on_intent` receives every interaction.
pub fn popover_view(model: &PopoverModel, theme: &Theme, on_intent: PopoverEmit) -> Div {
    let card = model.status.need_card();
    let mut root = div()
        .relative()
        .w(px(POPOVER_W))
        .bg(rgb(theme.palette.popover))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .rounded(px(RADIUS_WINDOW))
        .p(px(POPOVER_PAD))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .children(card.as_ref().map(|card| need_card(card, theme, &on_intent)))
        .child(header(model, theme, &on_intent));
    if card.is_none() {
        root = root.child(key_line(model, theme));
    }
    if let Some(app) = &model.status.key_paused_by {
        root = root.child(notice(
            format!("{app} has a password field open. The hold key works again when it closes."),
            Tone::Caution,
            theme,
        ));
    }
    if card.is_none() {
        root = root.child(access(model, theme, &on_intent));
    }
    root.child(recent(model, theme, &on_intent))
        .child(footer(model, theme, &on_intent))
        .children(model.toast.as_ref().map(|toast| {
            div()
                .absolute()
                .bottom(px(52.0))
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .child(
                    div()
                        .rounded(px(RADIUS_CONTROL))
                        .px(px(10.0))
                        .py(px(6.0))
                        .bg(rgb(theme.palette.text))
                        .text_size(px(12.0))
                        .font_family(ui_font())
                        .text_color(rgb(theme.palette.bg))
                        .child(toast.clone()),
                )
        }))
}

/// The card that asks for what is missing, one button per row.
fn need_card(card: &NeedCard, theme: &Theme, on_intent: &PopoverEmit) -> Div {
    let warning = theme.palette.warning;
    let rows = card.rows.iter().map(|(name, fix)| {
        let row = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .min_h(px(28.0))
            .child(stretch(body(*name, theme)));
        match fix {
            Some(fix) => row.child(button(
                fix.label(),
                ButtonKind::Primary,
                theme,
                true,
                Some(emit_tap(on_intent, PopoverIntent::Fix(*fix))),
            )),
            None => row.child(check_mark(theme)),
        }
    });
    div()
        .rounded(px(CARD_RADIUS))
        .p(px(12.0))
        .bg(tinted(warning, 0.09))
        .border_1()
        .border_color(tinted(warning, 0.45))
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .flex_col()
                .child(label(card.title.clone(), theme))
                .child(caption(card.text.clone(), theme)),
        )
        .children(rows)
}

fn header(model: &PopoverModel, theme: &Theme, on_intent: &PopoverEmit) -> Div {
    let status = &model.status;
    let (tone, headline) = status.headline();
    let (action, enabled) = status.model.action();
    let kind = if action == ModelAction::Download {
        ButtonKind::Primary
    } else {
        ButtonKind::Secondary
    };
    let tap = enabled.then(|| emit_tap(on_intent, PopoverIntent::Model(action)));
    let mut column = div()
        .flex_1()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(title("Jisuno", theme))
                .child(status_pill(headline, tone, theme)),
        )
        .child(caption(status.detail(), theme))
        .child(
            div()
                .flex()
                .mt(px(6.0))
                .child(button(action.label(), kind, theme, enabled, tap)),
        );
    if let ModelPresence::Downloading { percent } = status.model {
        column = column.child(div().mt(px(6.0)).child(progress_bar(percent, theme)));
    }
    div()
        .flex()
        .gap(px(12.0))
        .p(px(12.0))
        .rounded(px(CARD_RADIUS))
        .bg(rgb(theme.palette.panel))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .child(mark_tile(POPOVER_MARK))
        .child(column)
}

/// How to dictate, in one line.
fn key_line(model: &PopoverModel, theme: &Theme) -> Div {
    let line = div().flex().items_center().gap(px(6.0)).px(px(4.0));
    match &model.status.dictate_key {
        Some(key) => line
            .child(caption("Hold", theme))
            .child(key_cap(key.clone(), theme))
            .child(caption("and speak. Let go to insert.", theme)),
        None => line.child(caption("Set a dictation key in Settings.", theme)),
    }
}

/// What the system allows: one line, the details on click.
fn access(model: &PopoverModel, theme: &Theme, on_intent: &PopoverEmit) -> Div {
    let (name, state) = match model.status.system {
        System::MacOs => ("Permissions", "Both allowed"),
        System::Omarchy => ("Omarchy", "Connected"),
        System::Linux => ("Hyprland", "Connected"),
    };
    let chevron = if model.access_open {
        Icon::ChevronDown
    } else {
        Icon::Chevron
    };
    let mut rows = vec![tappable(
        line()
            .child(check_mark(theme))
            .child(stretch(body(name, theme)))
            .child(caption(state, theme))
            .child(icon(chevron, 13.0, theme.palette.soft)),
        theme,
        emit_tap(on_intent, PopoverIntent::ToggleAccess),
    )];
    if model.access_open {
        let word = match model.status.system {
            System::MacOs => ["Allowed", "Allowed"],
            System::Omarchy | System::Linux => ["Found", "Jisuno"],
        };
        rows.extend(model.access_names().iter().zip(word).map(|(name, word)| {
            line()
                .child(stretch(body(*name, theme)))
                .child(badge(word, Tone::Ok, theme))
        }));
    }
    card(rows, theme)
}

fn recent(model: &PopoverModel, theme: &Theme, on_intent: &PopoverEmit) -> Div {
    let rows = if model.recent.is_empty() {
        vec![div()
            .flex()
            .gap(px(10.0))
            .px(px(14.0))
            .py(px(12.0))
            .child(icon(Icon::Microphone, 18.0, theme.dictate_text))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(label("Nothing yet", theme))
                    .child(caption(
                        "Your last five dictations show here until you quit.",
                        theme,
                    )),
            )]
    } else {
        model
            .recent
            .iter()
            .enumerate()
            .map(|(index, item)| recent_row(index, item, theme, on_intent))
            .collect()
    };
    let hint = (!model.recent.is_empty()).then(|| caption("click to copy", theme));
    div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(6.0))
                .child(group_label("Recent, kept in memory only", theme))
                .children(hint),
        )
        .child(card(rows, theme))
}

fn recent_row(index: usize, item: &RecentItem, theme: &Theme, on_intent: &PopoverEmit) -> Div {
    let text = div()
        .text_size(px(crate::tokens::BODY.size))
        .line_height(px(crate::tokens::BODY.line))
        .truncate()
        .child(word_text(
            &finished_spans(&item.text, &item.word_confidence),
            theme,
        ));
    let mut row = line()
        .child(icon(Icon::Microphone, 13.0, theme.dictate_text))
        .child(stretch(text));
    if item.not_inserted {
        row = row.child(badge("not inserted", Tone::Warning, theme));
    }
    tappable(
        row.child(icon(Icon::Copy, 13.0, theme.palette.soft)),
        theme,
        emit_tap(on_intent, PopoverIntent::CopyRecent(index)),
    )
}

fn footer(model: &PopoverModel, theme: &Theme, on_intent: &PopoverEmit) -> Div {
    // Quit has no key on Linux, so no hint there.
    let quit = (model.status.system == System::MacOs).then(|| "⌘Q".to_string());
    let item = |name: &'static str, hint: Option<String>, intent| {
        tappable(
            div()
                .flex_auto()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .min_h(px(32.0))
                .pl(px(12.0))
                .pr(px(10.0))
                .rounded(px(9.0))
                .bg(rgb(theme.palette.panel))
                .border_1()
                .border_color(rgb(theme.palette.border))
                .child(body(name, theme))
                .children(hint.map(|hint| key_cap(hint, theme))),
            theme,
            emit_tap(on_intent, intent),
        )
    };
    div()
        .flex()
        .gap(px(8.0))
        .child(item(
            "Settings",
            model.settings_key.clone(),
            PopoverIntent::OpenSettings,
        ))
        .child(item("Quit", quit, PopoverIntent::Quit))
}
