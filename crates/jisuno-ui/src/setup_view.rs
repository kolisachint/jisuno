//! The Setup window view (macOS and Linux): renders a [`SetupModel`] at
//! [`SETUP_W`](crate::tokens::SETUP_W). One step is open at a time; each has
//! one button.

use std::rc::Rc;

use gpui::{div, prelude::*, px, rgb, Div, FontWeight};

use crate::components::{
    big_button, body, button, caption, display, key_cap, label, link, mark_tile, mono, notice,
    progress_bar, tinted, toggle, word_text, ButtonKind, Tap, Tone,
};
use crate::hud_model::finished_spans;
use crate::icons::{icon, Icon};
use crate::setup_model::{ConnectPlan, SetupIntent, SetupModel, SetupStep, StepState};
use crate::speech_model::ModelId;
use crate::status_model::{Fix, Need, System};
use crate::tokens::{ui_font, Theme, BUTTON_FILL, CARD_RADIUS, RADIUS_NOTICE};

/// Host callback: the intent plus the GPUI window and app.
pub type SetupEmit = Rc<dyn Fn(SetupIntent, &mut gpui::Window, &mut gpui::App)>;

fn emit_tap(on_intent: &SetupEmit, intent: SetupIntent) -> Tap {
    let on_intent = on_intent.clone();
    Rc::new(move |window, cx| on_intent(intent.clone(), window, cx))
}

/// Render the Setup window. `on_intent` receives every interaction.
pub fn setup_view(model: &SetupModel, theme: &Theme, on_intent: SetupEmit) -> Div {
    let steps = model
        .steps()
        .iter()
        .enumerate()
        .map(|(index, step)| step_view(model, *step, index + 1, theme, &on_intent));
    div()
        .size_full()
        .bg(rgb(theme.palette.bg))
        .px(px(28.0))
        .pt(px(26.0))
        .pb(px(20.0))
        .flex()
        .flex_col()
        .gap(px(18.0))
        .child(head(model, theme))
        .child(
            div()
                .id("setup-steps")
                .flex_1()
                .min_h(px(0.0))
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .children(steps),
        )
        .child(foot(model, theme, &on_intent))
}

fn head(model: &SetupModel, theme: &Theme) -> Div {
    let (title, text) = if model.finished() {
        let key = model.status.dictate_key.as_deref().unwrap_or("your key");
        ("You're ready", format!("Hold {key} in any app and speak."))
    } else {
        (
            "Set up Jisuno",
            "Hold a key, speak, let go. Your words appear where you type.".to_string(),
        )
    };
    div()
        .flex()
        .items_center()
        .gap(px(14.0))
        .child(mark_tile(42.0))
        .child(
            div()
                .flex()
                .flex_col()
                .child(display(title, theme))
                .child(caption(text, theme).text_size(px(13.0))),
        )
}

fn foot(model: &SetupModel, theme: &Theme, on_intent: &SetupEmit) -> Div {
    let row = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .min_h(px(34.0));
    if !model.finished() {
        return row
            .child(link(
                "Finish later",
                theme,
                emit_tap(on_intent, SetupIntent::Close),
            ))
            .child(caption(model.left_line(), theme));
    }
    let login = emit_tap(on_intent, SetupIntent::SetLoginItem(!model.login_item));
    row.child(
        div()
            .flex()
            .items_center()
            .gap(px(9.0))
            .child(toggle(model.login_item, theme, Some(login)))
            .child(body("Start Jisuno when I log in", theme)),
    )
    .child(big_button(
        "Done",
        theme,
        emit_tap(on_intent, SetupIntent::Close),
    ))
}

/// The number, or the check once the step is done.
fn step_number(state: StepState, number: usize, theme: &Theme) -> Div {
    let disc = div()
        .size(px(22.0))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .flex_none()
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .font_family(ui_font());
    match state {
        StepState::Done => {
            disc.bg(tinted(theme.palette.ok, 0.16))
                .child(icon(Icon::Check, 14.0, theme.palette.ok))
        }
        StepState::Open => disc
            .bg(rgb(BUTTON_FILL))
            .text_color(rgb(0xffffff))
            .child(number.to_string()),
        StepState::Downloading(_) | StepState::Waiting => disc
            .border_1()
            .border_color(rgb(theme.palette.chip_line))
            .text_color(rgb(theme.palette.soft))
            .child(number.to_string()),
    }
}

fn step_view(
    model: &SetupModel,
    step: SetupStep,
    number: usize,
    theme: &Theme,
    on_intent: &SetupEmit,
) -> Div {
    let state = model.state(step);
    let system = model.status.system;
    let title = match state {
        StepState::Done | StepState::Downloading(_) => step.done_title(system),
        StepState::Open | StepState::Waiting => step.title(system),
    };
    let side = match (state, step) {
        (StepState::Downloading(percent), _) => Some(caption(
            format!("{percent}% of {}", model.size_of(model.selected)),
            theme,
        )),
        (StepState::Done, SetupStep::Model) => Some(caption(model.selected.short_name(), theme)),
        (StepState::Done, SetupStep::Connect) if system == System::Omarchy => Some(link(
            "Undo",
            theme,
            emit_tap(on_intent, SetupIntent::UndoConnect),
        )),
        _ => None,
    };
    let title = if state == StepState::Waiting {
        body(title, theme).text_color(rgb(theme.palette.soft))
    } else {
        label(title, theme)
    };
    let mut header = div()
        .flex()
        .items_center()
        .gap(px(12.0))
        .min_h(px(46.0))
        .px(px(14.0))
        .py(px(11.0))
        .child(step_number(state, number, theme))
        .child(title.flex_1().min_w(px(0.0)))
        .children(side);
    if state == StepState::Waiting {
        let tap = emit_tap(on_intent, SetupIntent::Focus(step));
        header = header
            .cursor_pointer()
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                tap(window, cx)
            });
    }
    let content = match (state, step) {
        (StepState::Downloading(percent), _) => Some(progress_bar(percent, theme)),
        (StepState::Open, SetupStep::Model) => Some(model_step(model, theme, on_intent)),
        (StepState::Open, SetupStep::Microphone) => Some(microphone_step(model, theme, on_intent)),
        (StepState::Open, SetupStep::Accessibility) => Some(fix_step(
            "One switch in System Settings, called Accessibility. With it, Jisuno sees the hold key and types your words into any app.",
            "Turn on Accessibility",
            Fix::Accessibility,
            "macOS can ask for your password or Touch ID. Jisuno never sees it.",
            theme,
            on_intent,
        )),
        (StepState::Open, SetupStep::Connect) => Some(connect_step(model, theme, on_intent)),
        (StepState::Open | StepState::Done, SetupStep::TryIt) => Some(try_step(model, theme)),
        _ => None,
    };
    let mut root = div()
        .flex_none()
        .rounded(px(CARD_RADIUS))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .bg(rgb(theme.palette.panel))
        .flex()
        .flex_col()
        .child(header);
    if state == StepState::Open {
        root = root
            .border_color(tinted(theme.dictate_fill, 0.7))
            .bg(rgb(theme.palette.bg));
    }
    if let Some(content) = content {
        // The body lines up with the title, past the number.
        root = root.child(div().pl(px(48.0)).pr(px(16.0)).pb(px(16.0)).child(content));
    }
    root
}

fn column() -> Div {
    div().flex().flex_col().items_start().gap(px(12.0))
}

/// Why, one button, and what happens next.
fn fix_step(
    why: &'static str,
    action: &'static str,
    fix: Fix,
    next: &'static str,
    theme: &Theme,
    on_intent: &SetupEmit,
) -> Div {
    column()
        .child(body(why, theme))
        .child(big_button(
            action,
            theme,
            emit_tap(on_intent, SetupIntent::Fix(fix)),
        ))
        .child(caption(next, theme))
}

fn microphone_step(model: &SetupModel, theme: &Theme, on_intent: &SetupEmit) -> Div {
    let refused = model
        .status
        .needs
        .contains(&Need::Microphone { refused: true });
    if refused {
        return column()
            .child(body(
                "The microphone is off for Jisuno. macOS asks only once, so the switch is now in System Settings.",
                theme,
            ))
            .child(big_button(
                Fix::MicrophoneSettings.label(),
                theme,
                emit_tap(on_intent, SetupIntent::Fix(Fix::MicrophoneSettings)),
            ));
    }
    fix_step(
        "Jisuno listens only while you hold the key.",
        "Allow the microphone",
        Fix::Microphone,
        "macOS asks you once. Choose Allow.",
        theme,
        on_intent,
    )
}

fn model_step(model: &SetupModel, theme: &Theme, on_intent: &SetupEmit) -> Div {
    let pick = |id: ModelId| {
        let selected = model.selected == id;
        let tap = emit_tap(on_intent, SetupIntent::PickModel(id));
        let (border, fill) = if selected {
            (theme.dictate_fill, theme.palette.selected)
        } else {
            (theme.palette.border, theme.palette.panel)
        };
        div()
            .flex_1()
            .min_w(px(0.0))
            .px(px(12.0))
            .py(px(10.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(rgb(border))
            .bg(rgb(fill))
            .cursor_pointer()
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                tap(window, cx)
            })
            .child(label(id.short_name(), theme))
            .child(caption(id.description(), theme))
    };
    column()
        .child(
            div()
                .w_full()
                .flex()
                .gap(px(8.0))
                .child(pick(ModelId::NemotronStreamingInt8))
                .child(pick(ModelId::V3)),
        )
        .child(big_button(
            format!("Download, {}", model.size_of(model.selected)),
            theme,
            emit_tap(on_intent, SetupIntent::Fix(Fix::DownloadModel)),
        ))
        .children(model.download_error.as_ref().map(|error| {
            notice(
                format!("The download failed: {error}"),
                Tone::Caution,
                theme,
            )
        }))
        .child(caption(
            "It runs on this computer. You can go on while it downloads.",
            theme,
        ))
}

fn connect_step(model: &SetupModel, theme: &Theme, on_intent: &SetupEmit) -> Div {
    if model.status.needs.contains(&Need::TextTools) {
        return column()
            .child(body(
                "The wtype tool is missing. Jisuno needs it to type.",
                theme,
            ))
            .child(big_button(
                Fix::TextTools.label(),
                theme,
                emit_tap(on_intent, SetupIntent::Fix(Fix::TextTools)),
            ))
            .child(caption(
                "The terminal asks for your password, not Jisuno.",
                theme,
            ));
    }
    let point = |glyph: Icon, content: Div| {
        div()
            .w_full()
            .flex()
            .items_start()
            .gap(px(9.0))
            .child(icon(glyph, 16.0, theme.dictate_text).mt(px(1.0)))
            .child(content.flex_1().min_w(px(0.0)))
    };
    let key = model
        .status
        .dictate_key
        .clone()
        .unwrap_or_else(|| "a key".into());
    let mut points = column().w_full().gap(px(7.0)).child(point(
        Icon::Keys,
        div()
            .flex()
            .items_center()
            .gap(px(5.0))
            .child(body("Hold", theme))
            .child(key_cap(key, theme))
            .child(body("to dictate with Jisuno.", theme)),
    ));
    let other = model.status.needs.iter().find_map(|need| match need {
        Need::DictationKey { other } => other.as_deref(),
        _ => None,
    });
    if let Some(other) = other {
        points = points.child(point(
            Icon::General,
            body(
                format!("{other} stays installed. It just stops using this key."),
                theme,
            ),
        ));
    }
    let mut after = "No password. You can undo it here.";
    match &model.connect {
        ConnectPlan::Omarchy { files } => {
            points = points.child(point(
                Icon::File,
                div()
                    .flex()
                    .flex_wrap()
                    .gap(px(4.0))
                    .child(body("Small files go in your home folder.", theme))
                    .child(link(
                        if model.files_open {
                            "Hide them"
                        } else {
                            "Show them"
                        },
                        theme,
                        emit_tap(on_intent, SetupIntent::ToggleFiles),
                    )),
            ));
            if model.files_open {
                points = points.child(
                    div()
                        .w_full()
                        .rounded(px(RADIUS_NOTICE))
                        .bg(rgb(theme.palette.ground))
                        .px(px(12.0))
                        .py(px(9.0))
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .children(files.iter().map(|file| mono(file.clone(), theme)))
                        .child(caption(
                            "Then Omarchy switches its dictation to jisuno and reloads Hyprland.",
                            theme,
                        )),
                );
            }
        }
        ConnectPlan::Hyprland { line } => {
            points = points.child(point(
                Icon::File,
                div()
                    .flex()
                    .flex_col()
                    .items_start()
                    .gap(px(4.0))
                    .child(body(
                        "To keep the key after a restart, add this line to hyprland.conf:",
                        theme,
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(mono(line.clone(), theme))
                            .child(button(
                                "Copy",
                                ButtonKind::Secondary,
                                theme,
                                true,
                                Some(emit_tap(on_intent, SetupIntent::CopyLine(line.clone()))),
                            )),
                    ),
            ));
            after = "No password. Jisuno does not change hyprland.conf.";
        }
    }
    column()
        .child(points)
        .child(big_button(
            "Connect",
            theme,
            emit_tap(on_intent, SetupIntent::Fix(Fix::ConnectKey)),
        ))
        .children(
            model
                .connect_error
                .as_ref()
                .map(|error| notice(error.clone(), Tone::Caution, theme)),
        )
        .child(caption(after, theme))
}

fn try_step(model: &SetupModel, theme: &Theme) -> Div {
    let mut root = column();
    if model.tried.is_none() {
        root = root.child(if model.status.model.downloaded() {
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(body("Hold", theme))
                .children(
                    model
                        .status
                        .dictate_key
                        .as_ref()
                        .map(|key| key_cap(key.clone(), theme).min_h(px(26.0)).px(px(10.0))),
                )
                .child(body("and say something. Let go to insert it.", theme))
        } else {
            body("You can try it when the download finishes.", theme)
        });
    }
    let text = model
        .tried
        .as_ref()
        .map(|tried| word_text(&finished_spans(&tried.text, &tried.word_confidence), theme));
    root = root.child(
        div()
            .w_full()
            .min_h(px(78.0))
            .rounded(px(10.0))
            .border_1()
            .border_color(rgb(theme.palette.chip_line))
            .bg(rgb(theme.palette.bg))
            .px(px(12.0))
            .py(px(10.0))
            .text_size(px(14.0))
            .line_height(px(22.0))
            .children(text),
    );
    if model.tried.is_some() {
        root = root.child(caption(
            "Red words: Jisuno is not sure. Yellow words: slightly unsure. Check the red ones first.",
            theme,
        ));
    }
    root
}
