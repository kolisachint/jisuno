//! The Settings window view (macOS and Linux): renders a [`SettingsModel`]
//! filling its window (opens at 860 x 580, `spec-ui.md` B, and resizes): a
//! 208 pt sidebar on `ground`, the pane on `bg`, and cards of rows built from
//! `components`. System fonts (see `tokens::ui_font`). Every length is in rems
//! (`tokens::u`), so the host's window rem size zooms the whole view.
//!
//! The view emits [`SettingsIntent`]s through the callback; the host writes
//! files and feeds updated models back. Key recording: the key cell enters
//! recording mode on click and the host feeds recorded keys back into
//! [`feed_recorded_key`](crate::settings_model::feed_recorded_key).

use std::rc::Rc;

use gpui::{div, prelude::*, rgb, Div, FontWeight};
use jisuno_logic::keybindings::Platform;

use crate::components::{
    badge, body, button, caption, card_row, glyph, group_label, key_cap, label, mic_orb, mono,
    notice, page_header, progress_bar, section, segmented, status_dot, stepper, swatch, tag,
    tappable_row, tinted, toggle, ButtonKind, Segment, Tap, Tone,
};
use crate::settings_model::{
    zoom_label, AppearanceModel, AudioModel, CardAction, CardDownload, CardStatus, FileRow,
    GeneralModel, KeybindingRow, ModelCard, ModelPaneModel, Pane, PerfRow, SettingsIntent,
    SettingsModel, ZoomChange,
};
use crate::tokens::{
    parse_hex, u, ui_font, Theme, BODY, CARD_RADIUS, CARD_ROW_MIN_H, LABEL, RADIUS_KBD,
    RADIUS_WINDOW, SECTION_GAP, SETTINGS_BODY_PAD, SETTINGS_NAV_W, SIDEBAR_HEADER_ORB,
    SIDEBAR_ITEM_H, TITLE, ZOOM_MAX, ZOOM_MIN,
};

/// Host callback: receives the intent plus the GPUI window/app so the
/// host can update its state (`entity.update(cx, …)`) and perform the
/// file/OS side of the intent.
pub type SettingsEmit = Rc<dyn Fn(SettingsIntent, &mut gpui::Window, &mut gpui::App)>;

/// A tap handler for plain buttons (no intent of its own).
pub type SettingsTap = Tap;

/// A tap that emits `intent`.
fn emit_tap(on_intent: &SettingsEmit, intent: SettingsIntent) -> Tap {
    let on_intent = on_intent.clone();
    Rc::new(move |window: &mut gpui::Window, cx: &mut gpui::App| {
        on_intent(intent.clone(), window, cx);
    })
}

/// A tap that writes one `settings.json` / `theme.json` key.
fn set_tap(
    on_intent: &SettingsEmit,
    file: &'static str,
    key: &str,
    value: serde_json::Value,
) -> Tap {
    emit_tap(
        on_intent,
        SettingsIntent::SetSetting {
            file,
            key: key.to_string(),
            value,
        },
    )
}

/// A segmented choice over string values: the current one is selected and
/// inert, the others write `key`.
fn options(
    choices: &[(&str, &str)],
    current: &str,
    theme: &Theme,
    file: &'static str,
    key: &str,
    on_intent: &SettingsEmit,
) -> Div {
    let segments = choices
        .iter()
        .map(|(value, text)| {
            let selected = *value == current;
            let tap = (!selected).then(|| {
                set_tap(
                    on_intent,
                    file,
                    key,
                    serde_json::Value::String((*value).to_string()),
                )
            });
            Segment::new(*text, selected, tap)
        })
        .collect();
    segmented(segments, theme)
}

/// A stepper over an integer in `range`, moving by `step`, showing `text`.
#[allow(clippy::too_many_arguments)]
fn int_stepper(
    value: u32,
    text: String,
    range: (u32, u32),
    step: u32,
    theme: &Theme,
    file: &'static str,
    key: &str,
    on_intent: &SettingsEmit,
) -> Div {
    let (min, max) = range;
    let dec = (value > min).then(|| {
        set_tap(
            on_intent,
            file,
            key,
            serde_json::Value::from(value.saturating_sub(step).max(min)),
        )
    });
    let inc = (value < max).then(|| {
        set_tap(
            on_intent,
            file,
            key,
            serde_json::Value::from((value + step).min(max)),
        )
    });
    stepper(text, theme, dec, inc)
}

/// Render the Settings window. `on_intent` receives every interaction.
pub fn settings_view(model: &SettingsModel, theme: &Theme, on_intent: SettingsEmit) -> Div {
    div()
        .size_full()
        .bg(rgb(theme.palette.bg))
        .rounded(u(RADIUS_WINDOW))
        .overflow_hidden()
        .flex()
        .flex_row()
        .child(sidebar(model, theme, &on_intent))
        .child(
            div()
                .id("settings-pane")
                .flex_1()
                .min_w(u(0.0))
                .h_full()
                .overflow_y_scroll()
                .bg(rgb(theme.palette.bg))
                .px(u(SETTINGS_BODY_PAD))
                .pt(u(SETTINGS_BODY_PAD))
                .pb(u(SETTINGS_BODY_PAD))
                .child(pane_body(model, theme, &on_intent)),
        )
}

/// The pane glyphs in the sidebar (plain Unicode, one per pane).
fn pane_glyph(pane: Pane) -> &'static str {
    match pane {
        Pane::General => "◎",
        Pane::Audio => "∿",
        Pane::Model => "◈",
        Pane::Keybindings => "⌘",
        Pane::Commands => "⏎",
        Pane::Appearance => "◐",
        Pane::Performance => "↯",
        Pane::Files => "▤",
    }
}

fn sidebar(model: &SettingsModel, theme: &Theme, on_intent: &SettingsEmit) -> Div {
    let mut nav = div().flex().flex_col().gap(u(2.0)).pt(u(SECTION_GAP));
    for pane in Pane::all() {
        nav = nav.child(sidebar_item(pane, pane == model.pane, theme, on_intent));
    }
    let header = div()
        .flex()
        .items_center()
        .gap(u(10.0))
        .px(u(4.0))
        .child(mic_orb(SIDEBAR_HEADER_ORB))
        .child(
            div()
                .flex()
                .flex_col()
                .min_w(u(0.0))
                .child(
                    div()
                        .text_size(u(TITLE.size))
                        .font_weight(FontWeight::SEMIBOLD)
                        .font_family(ui_font())
                        .text_color(rgb(theme.palette.text))
                        .child("Jisuno"),
                )
                .child(caption(format!("v{}", model.version), theme)),
        );
    // Two lines: the model (with its latency) and its state.
    let (model_name, model_state) = model.model.sidebar_parts();
    let model_line = div()
        .px(u(4.0))
        .pt(u(8.0))
        .flex()
        .flex_col()
        .child(caption(model_name, theme))
        .child(caption(model_state, theme));
    div()
        .w(u(SETTINGS_NAV_W))
        .h_full()
        .flex_shrink_0()
        .bg(rgb(theme.palette.ground))
        .px(u(12.0))
        .pt(u(18.0))
        .flex()
        .flex_col()
        .child(header)
        .child(model_line)
        .child(nav)
        .child(div().flex_1())
        .child(zoom_row(model.zoom, theme, on_intent))
}

/// The sidebar's zoom stepper (`−  100%  +`): the same steps as Cmd/Ctrl
/// with `-`, `=` and `0`.
fn zoom_row(zoom: f32, theme: &Theme, on_intent: &SettingsEmit) -> Div {
    let out = (zoom > ZOOM_MIN + 1e-3)
        .then(|| emit_tap(on_intent, SettingsIntent::Zoom(ZoomChange::Out)));
    let zin =
        (zoom < ZOOM_MAX - 1e-3).then(|| emit_tap(on_intent, SettingsIntent::Zoom(ZoomChange::In)));
    div()
        .px(u(4.0))
        .pb(u(14.0))
        .flex()
        .items_center()
        .justify_between()
        .gap(u(8.0))
        .child(caption("Zoom", theme))
        .child(stepper(zoom_label(zoom), theme, out, zin))
}

fn sidebar_item(pane: Pane, selected: bool, theme: &Theme, on_intent: &SettingsEmit) -> Div {
    let mut item = div()
        .relative()
        .h(u(SIDEBAR_ITEM_H))
        .px(u(10.0))
        .flex()
        .items_center()
        .gap(u(10.0))
        .rounded(u(8.0))
        .text_size(u(BODY.size))
        .font_family(ui_font());
    if selected {
        item = item
            .bg(rgb(theme.palette.selected))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(theme.palette.text))
            .child(
                div()
                    .absolute()
                    .left(u(0.0))
                    .top(u((SIDEBAR_ITEM_H - 16.0) / 2.0))
                    .w(u(3.0))
                    .h(u(16.0))
                    .rounded_full()
                    .bg(rgb(theme.dictate_fill)),
            );
    } else {
        let hover = tinted(theme.palette.text, 0.05);
        let tap = emit_tap(on_intent, SettingsIntent::SelectPane(pane));
        item = item
            .text_color(rgb(theme.palette.text))
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_mouse_down(
                gpui::MouseButton::Left,
                move |_, window: &mut gpui::Window, cx: &mut gpui::App| tap(window, cx),
            );
    }
    let glyph_color = if selected {
        theme.dictate_text
    } else {
        theme.palette.soft
    };
    item.child(glyph(pane_glyph(pane), glyph_color))
        .child(pane.title().to_string())
}

/// Page wrapper: header, then sections separated by the section gap.
fn page(title: &str, subtitle: &str, sections: Vec<Div>, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(u(SECTION_GAP))
        .child(page_header(title, subtitle, theme))
        .children(sections)
}

fn pane_body(model: &SettingsModel, theme: &Theme, on_intent: &SettingsEmit) -> Div {
    match model.pane {
        Pane::General => general_pane(&model.general, theme, on_intent),
        Pane::Audio => audio_pane(&model.audio, theme, on_intent),
        Pane::Model => model_pane(&model.model, theme, on_intent),
        Pane::Keybindings => keybindings_pane(model, theme, on_intent),
        Pane::Commands => commands_pane(model, theme),
        Pane::Appearance => appearance_pane(&model.appearance, theme, on_intent),
        Pane::Performance => performance_pane(model, theme, on_intent),
        Pane::Files => files_pane(&model.files, theme, on_intent),
    }
}

fn general_pane(general: &GeneralModel, theme: &Theme, on_intent: &SettingsEmit) -> Div {
    let overlay = section(
        "Overlay",
        vec![
            card_row(
                "Position",
                Some("Where the HUD appears. Text cursor keeps it beside the line you are typing, at the notch when an app does not say where its cursor is. Off hides it; failures still show in the popover and icon."),
                options(
                    &[
                        ("caret", "Text cursor"),
                        ("notch", "Notch"),
                        ("cursor", "Mouse"),
                        ("off", "Off"),
                    ],
                    &general.hud,
                    theme,
                    "settings",
                    "hud",
                    on_intent,
                ),
                theme,
            ),
            card_row(
                "Live text",
                Some("Words appear as you speak. Needs a warm model."),
                toggle(
                    general.partials,
                    theme,
                    Some(set_tap(
                        on_intent,
                        "settings",
                        "partials",
                        serde_json::Value::Bool(!general.partials),
                    )),
                ),
                theme,
            ),
            card_row(
                "Show confidence",
                Some("Confidence badge in the HUD. Low-confidence words are underlined."),
                toggle(
                    general.hud_confidence,
                    theme,
                    Some(set_tap(
                        on_intent,
                        "settings",
                        "hud_confidence",
                        serde_json::Value::Bool(!general.hud_confidence),
                    )),
                ),
                theme,
            ),
        ],
        theme,
    );
    let apps = if general.insert_type_apps.is_empty() {
        "None".to_string()
    } else {
        general.insert_type_apps.join(", ")
    };
    let insertion = section(
        "Insertion",
        vec![
            card_row(
                "Insert by",
                Some("Paste keeps your clipboard. Type is used for the apps below and when paste fails."),
                options(
                    &[("paste", "Paste"), ("type", "Type")],
                    &general.insert,
                    theme,
                    "settings",
                    "insert",
                    on_intent,
                ),
                theme,
            ),
            card_row(
                "Apps that take typing",
                Some("Bundle ids from insert_type_apps"),
                mono(apps, theme),
                theme,
            ),
            card_row(
                "Dictionary",
                Some("Words Jisuno writes wrong, and how to write them, e.g. \"jisu no\": \"Jisuno\". Edit opens the dictionary in settings.json."),
                div()
                    .flex()
                    .items_center()
                    .gap(u(10.0))
                    .child(caption(
                        match general.dictionary_words {
                            0 => "No words".to_string(),
                            1 => "1 word".to_string(),
                            n => format!("{n} words"),
                        },
                        theme,
                    ))
                    .child(button(
                        "Edit",
                        ButtonKind::Secondary,
                        theme,
                        true,
                        Some(emit_tap(on_intent, SettingsIntent::EditDictionary)),
                    )),
                theme,
            ),
            card_row(
                "Restore clipboard",
                Some("Put back what you copied after a paste."),
                toggle(
                    general.restore_clipboard,
                    theme,
                    Some(set_tap(
                        on_intent,
                        "settings",
                        "restore_clipboard",
                        serde_json::Value::Bool(!general.restore_clipboard),
                    )),
                ),
                theme,
            ),
        ],
        theme,
    );
    let session = section(
        "Session",
        vec![
            card_row(
                "Dictation limit",
                Some("Stops a dictation after this long. The HUD counts down the last 15 s."),
                int_stepper(
                    general.dictation_limit_s,
                    format!("{} s", general.dictation_limit_s),
                    (10, 600),
                    10,
                    theme,
                    "settings",
                    "dictation_limit_s",
                    on_intent,
                ),
                theme,
            ),
            card_row(
                "Hands-free stops after silence",
                Some("Silence that ends a hands-free dictation. Hold keys end on key-up."),
                int_stepper(
                    general.hands_free_silence_ms,
                    format!("{} ms", general.hands_free_silence_ms),
                    (200, 5000),
                    100,
                    theme,
                    "settings",
                    "hands_free_silence_ms",
                    on_intent,
                ),
                theme,
            ),
            card_row(
                "Sounds",
                Some("Short tone on start, stop and cancel."),
                toggle(
                    general.sounds,
                    theme,
                    Some(set_tap(
                        on_intent,
                        "settings",
                        "sounds",
                        serde_json::Value::Bool(!general.sounds),
                    )),
                ),
                theme,
            ),
            card_row(
                "Launch at login",
                Some("Start Jisuno when you log in."),
                toggle(
                    general.login_item,
                    theme,
                    Some(set_tap(
                        on_intent,
                        "settings",
                        "login_item",
                        serde_json::Value::Bool(!general.login_item),
                    )),
                ),
                theme,
            ),
        ],
        theme,
    );
    page(
        "General",
        "Written to settings.json at once and hot-reloaded.",
        vec![overlay, insertion, session],
        theme,
    )
}

fn audio_pane(audio: &AudioModel, theme: &Theme, on_intent: &SettingsEmit) -> Div {
    let rows: Vec<Div> = audio
        .devices
        .iter()
        .map(|device| {
            let selected = *device == audio.input_device;
            let tap = (!selected).then(|| {
                set_tap(
                    on_intent,
                    "settings",
                    "input_device",
                    serde_json::Value::String(device.clone()),
                )
            });
            let mut content = div()
                .flex()
                .flex_1()
                .items_center()
                .justify_between()
                .child(body(
                    if device == "system" {
                        "System input".to_string()
                    } else {
                        device.clone()
                    },
                    theme,
                ));
            if selected {
                content = content.child(
                    div()
                        .text_size(u(LABEL.size))
                        .text_color(rgb(theme.dictate_text))
                        .child("✓ In use"),
                );
            }
            tappable_row(theme, tap, content)
        })
        .collect();
    let mut sections = vec![section("Input device", rows, theme)];
    let mut notes = div().flex().flex_col().gap(u(8.0));
    let mut has_note = false;
    if let Some(warning) = audio.bluetooth_warning() {
        notes = notes.child(notice(warning, Tone::Warning, theme));
        has_note = true;
    }
    if let Some(note) = audio.missing_device_note() {
        notes = notes.child(notice(note, Tone::Caution, theme));
        has_note = true;
    }
    if has_note {
        sections.push(notes);
    }
    sections.push(section(
        "Check",
        vec![card_row(
            "Test the microphone",
            Some("Shows the level meter for two seconds. Nothing is recorded."),
            button(
                "Test",
                ButtonKind::Secondary,
                theme,
                !audio.testing_mic,
                (!audio.testing_mic).then(|| emit_tap(on_intent, SettingsIntent::TestMic)),
            ),
            theme,
        )],
        theme,
    ));
    page(
        "Audio",
        "Devices come from the system. A missing device falls back to the system input with a HUD note.",
        sections,
        theme,
    )
}

fn model_card_view(card: &ModelCard, theme: &Theme, on_intent: &SettingsEmit) -> Div {
    let file = card.id.file_id();
    let action = card.action();
    let kind = match action {
        CardAction::Download => ButtonKind::Primary,
        CardAction::Use | CardAction::Cancel | CardAction::Cancelling => ButtonKind::Secondary,
        CardAction::Remove => ButtonKind::Destructive,
    };
    let intent = match action {
        CardAction::Download => Some(SettingsIntent::DownloadModel(file)),
        CardAction::Use => Some(SettingsIntent::SelectModel(card.id)),
        CardAction::Remove => Some(SettingsIntent::RemoveModel(file)),
        CardAction::Cancel => Some(SettingsIntent::CancelDownload(file)),
        CardAction::Cancelling => None,
    };
    let enabled = card.action_enabled();
    let tap = intent
        .filter(|_| enabled)
        .map(|intent| emit_tap(on_intent, intent));
    let mut traits = div()
        .flex()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap(u(6.0))
        .child(label(card.name.clone(), theme));
    for name in &card.badges {
        traits = if matches!(name.as_str(), "Default" | "Streaming") {
            traits.child(badge(name.clone(), Tone::Accent, theme))
        } else {
            traits.child(tag(name.clone(), theme))
        };
    }
    traits = traits.child(tag(card.size_label.clone(), theme));
    let mut left = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(u(0.0))
        .gap(u(4.0))
        .child(traits)
        .child(caption(card.description.clone(), theme));
    if let Some(line) = card.progress_line() {
        left = left.child(caption(line, theme));
    }
    if let Some(line) = card.failure_line() {
        left = left.child(notice(line, Tone::Caution, theme));
    }
    if let Some(line) = card.notice.clone() {
        left = left.child(notice(line, Tone::Caution, theme));
    }
    let right = div()
        .flex()
        .flex_col()
        .items_end()
        .gap(u(8.0))
        .flex_shrink_0()
        .child(badge(
            card.status.label(),
            status_tone_for(card.status),
            theme,
        ))
        .child(button(action.label(), kind, theme, enabled, tap));
    let mut root = div()
        .flex()
        .items_center()
        .gap(u(16.0))
        .px(u(14.0))
        .py(u(12.0))
        .rounded(u(CARD_RADIUS))
        .border_1()
        .border_color(rgb(theme.palette.border))
        .bg(rgb(theme.palette.panel))
        .child(left)
        .child(right);
    if card.selected {
        root = root
            .border_2()
            .border_color(rgb(theme.dictate_fill))
            .bg(rgb(theme.palette.selected));
    }
    root
}

/// Badge tone for a model's file/memory status (Loaded ok, Downloaded soft,
/// Not downloaded warning).
fn status_tone_for(status: CardStatus) -> Tone {
    match status {
        CardStatus::Loaded => Tone::Ok,
        CardStatus::Downloaded => Tone::Soft,
        CardStatus::NotDownloaded => Tone::Warning,
    }
}

fn model_pane(model: &ModelPaneModel, theme: &Theme, on_intent: &SettingsEmit) -> Div {
    let cards: Vec<Div> = model
        .cards
        .iter()
        .map(|card| model_card_view(card, theme, on_intent))
        .collect();
    let speech = div()
        .flex()
        .flex_col()
        .gap(u(6.0))
        .child(group_label("Speech models", theme))
        .child(div().flex().flex_col().gap(u(8.0)).children(cards));
    let mut sections = vec![speech];
    if let Some(latency) = &model.latency {
        let options = latency
            .options_ms
            .iter()
            .zip(latency.segment_labels())
            .map(|(ms, text)| {
                let selected = *ms == latency.selected_ms;
                let tap = (!selected).then(|| emit_tap(on_intent, SettingsIntent::SetLatency(*ms)));
                Segment::new(text, selected, tap)
            })
            .collect();
        sections.push(section(
            "Streaming latency",
            vec![
                card_row(
                    "Latency",
                    Some("Trades speed for accuracy."),
                    segmented(options, theme),
                    theme,
                ),
                div()
                    .px(u(14.0))
                    .py(u(10.0))
                    .child(caption(latency.caption(), theme)),
            ],
            theme,
        ));
    }
    let load_row = card_row(
        "Load",
        Some("On demand loads at first use. At login loads when you log in."),
        options(
            &[("on_demand", "On demand"), ("at_login", "At login")],
            &model.load_policy,
            theme,
            "settings",
            "model_load",
            on_intent,
        ),
        theme,
    );
    let idle = model.unload_after_idle_min;
    let idle_row = card_row(
        "Unload after idle",
        Some("Frees the model's memory. 0 keeps it loaded."),
        int_stepper(
            idle,
            if idle == 0 {
                "never".to_string()
            } else {
                format!("{idle} min")
            },
            (0, 240),
            1,
            theme,
            "settings",
            "unload_after_idle_min",
            on_intent,
        ),
        theme,
    );
    let state_tone = if model.warm {
        Tone::Ok
    } else if model.loading
        || matches!(
            model.download,
            CardDownload::Running(_) | CardDownload::Cancelling
        )
    {
        Tone::Warning
    } else if model.downloaded {
        Tone::Soft
    } else {
        Tone::Caution
    };
    let mut state = div()
        .flex()
        .items_center()
        .justify_between()
        .gap(u(12.0))
        .min_h(u(CARD_ROW_MIN_H))
        .px(u(14.0))
        .py(u(10.0))
        .child(
            div()
                .flex()
                .items_center()
                .gap(u(8.0))
                .child(status_dot(state_tone, theme))
                .child(body(model.state_line(), theme)),
        );
    if let CardDownload::Running(percent) = model.download {
        state = state.child(div().w(u(120.0)).child(progress_bar(percent, theme)));
    }
    state = state.child(
        div()
            .flex()
            .items_center()
            .gap(u(8.0))
            .flex_shrink_0()
            .child(button(
                "Warm now",
                ButtonKind::Secondary,
                theme,
                model.downloaded && !model.warm,
                (model.downloaded && !model.warm)
                    .then(|| emit_tap(on_intent, SettingsIntent::WarmModel)),
            ))
            .child(button(
                "Unload now",
                ButtonKind::Secondary,
                theme,
                model.warm,
                model
                    .warm
                    .then(|| emit_tap(on_intent, SettingsIntent::UnloadModel)),
            )),
    );
    sections.push(section("Memory", vec![load_row, idle_row, state], theme));
    page(
        "Model",
        "One model is loaded at a time. Switching unloads the current one.",
        sections,
        theme,
    )
}

fn keybindings_pane(model: &SettingsModel, theme: &Theme, on_intent: &SettingsEmit) -> Div {
    let linux = model.platform == Platform::Linux;
    let mut rows = vec![div()
        .flex()
        .items_center()
        .gap(u(10.0))
        .px(u(14.0))
        .py(u(8.0))
        .child(div().w(u(190.0)).child(group_label("Command", theme)))
        .child(div().w(u(130.0)).child(group_label("Key", theme)))
        .child(div().w(u(90.0)).child(group_label("When", theme)))
        .child(div().w(u(50.0)).child(group_label("Mode", theme)))
        .child(div().flex_1())];
    for row in &model.keybinding_rows {
        rows.push(keybinding_row_view(model, row, theme, on_intent));
    }
    if linux {
        return page(
            "Keybindings",
            "On Linux, Hyprland owns the keys. Edit keybindings.json, then write the Hyprland config.",
            vec![
                section("Shortcuts", rows, theme),
                section("Hyprland", hyprland_rows(model, theme, on_intent), theme),
            ],
            theme,
        );
    }
    page(
        "Keybindings",
        "keybindings.json. Click a key, then press the new keys. Esc cancels. Save is immediate.",
        vec![section("Shortcuts", rows, theme)],
        theme,
    )
}

/// Linux Keybindings: the config write and the bindings row. Stock shows
/// the `source = …` line for `hyprland.conf`; Omarchy shows the bare
/// `shortcuts.lua` path (it loads itself). The status derives from the
/// model path, so custom `XDG_CONFIG_HOME` layouts read correctly.
fn hyprland_rows(model: &SettingsModel, theme: &Theme, on_intent: &SettingsEmit) -> Vec<Div> {
    let status = if model.hyprland_conf_written {
        format!("Written to {}", model.hyprland_source)
    } else {
        "Not written yet".to_string()
    };
    let write = button(
        "Write Hyprland config",
        ButtonKind::Primary,
        theme,
        true,
        Some(emit_tap(on_intent, SettingsIntent::WriteHyprlandConfig)),
    );
    let line = model.hyprland_source_display();
    vec![
        card_row("Hyprland config", Some(status.as_str()), write, theme),
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap(u(14.0))
            .px(u(14.0))
            .pb(u(10.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(u(4.0))
                    .min_w(u(0.0))
                    .child(mono(line.clone(), theme))
                    .child(caption(model.hyprland_source_detail.clone(), theme)),
            )
            .child(button(
                "Copy",
                ButtonKind::Secondary,
                theme,
                true,
                Some(emit_tap(on_intent, SettingsIntent::CopyText(line))),
            )),
    ]
}

fn keybinding_row_view(
    model: &SettingsModel,
    row: &KeybindingRow,
    theme: &Theme,
    on_intent: &SettingsEmit,
) -> Div {
    // Linux: the table is read-only, so no key recording and no reset.
    let read_only = model.platform == Platform::Linux;
    let recording = model
        .recording
        .as_ref()
        .is_some_and(|r| r.command == row.command && r.when == row.when);
    let key_copy = if recording {
        model
            .recording
            .as_ref()
            .map(|r| r.live_display.clone())
            .unwrap_or_else(|| "Press keys…".into())
    } else {
        row.key_display()
    };
    let (command, when) = (row.command, row.when);
    let mut key_cell = key_cap(key_copy, theme)
        .min_h(u(26.0))
        .px(u(10.0))
        .rounded(u(RADIUS_KBD));
    if !read_only {
        key_cell = key_cell
            .cursor_pointer()
            .on_mouse_down(gpui::MouseButton::Left, {
                let tap = emit_tap(on_intent, SettingsIntent::StartRecording { command, when });
                move |_, window: &mut gpui::Window, cx: &mut gpui::App| tap(window, cx)
            });
    }
    if recording {
        key_cell = key_cell
            .border_color(rgb(theme.dictate_fill))
            .text_color(rgb(theme.dictate_text));
    }
    let reset = (!read_only).then(|| {
        div()
            .text_size(u(BODY.size))
            .font_family(ui_font())
            .text_color(rgb(theme.dictate_text))
            .cursor_pointer()
            .on_mouse_down(gpui::MouseButton::Left, {
                let tap = emit_tap(on_intent, SettingsIntent::ResetBinding(command));
                move |_, window: &mut gpui::Window, cx: &mut gpui::App| tap(window, cx)
            })
            .child("Set to default")
    });
    let mut line = div()
        .flex()
        .items_center()
        .gap(u(10.0))
        .px(u(14.0))
        .py(u(8.0))
        .min_h(u(40.0))
        .child(
            div()
                .w(u(190.0))
                .child(mono(row.command.id().to_string(), theme)),
        )
        .child(div().w(u(130.0)).child(key_cell))
        .child(
            div()
                .w(u(90.0))
                .child(caption(row.when_display().to_string(), theme)),
        )
        .child(div().w(u(50.0)).child(caption(
            if row.hold {
                "hold".into()
            } else {
                String::new()
            },
            theme,
        )))
        .child(div().flex_1().flex().justify_end().children(reset));
    let mut pane = div().flex().flex_col();
    if let Some(conflict) = &model.pending_conflict {
        if recording {
            let taken = conflict.taken_by_line();
            pane = pane.child(
                div()
                    .flex()
                    .items_center()
                    .gap(u(8.0))
                    .px(u(14.0))
                    .pb(u(8.0))
                    .child(body(taken, theme))
                    .child(button(
                        "Replace",
                        ButtonKind::Primary,
                        theme,
                        true,
                        Some(emit_tap(on_intent, SettingsIntent::ReplaceBinding)),
                    ))
                    .child(button(
                        "Cancel",
                        ButtonKind::Secondary,
                        theme,
                        true,
                        Some(emit_tap(on_intent, SettingsIntent::CancelRecording)),
                    )),
            );
        }
    }
    if let Some((command, message)) = &model.keybinding_error {
        if *command == row.command {
            pane = pane.child(div().px(u(14.0)).pb(u(8.0)).child(notice(
                message.clone(),
                Tone::Caution,
                theme,
            )));
        }
    }
    if let Some((command, warning)) = &model.keybinding_warning {
        if *command == row.command {
            pane = pane.child(div().px(u(14.0)).pb(u(8.0)).child(notice(
                warning.clone(),
                Tone::Warning,
                theme,
            )));
        }
    }
    line = line.flex_shrink_0();
    pane.child(line)
}

fn commands_pane(model: &SettingsModel, theme: &Theme) -> Div {
    let builtin: Vec<Div> = if model.builtin_commands.is_empty() {
        vec![empty_row("None.", theme)]
    } else {
        model
            .builtin_commands
            .iter()
            .map(|row| command_row_view(&row.say.join(", "), &row.steps, row.confirm, theme))
            .collect()
    };
    let agents: Vec<Div> = if model.agent_commands.is_empty() {
        vec![empty_row("None.", theme)]
    } else {
        model
            .agent_commands
            .iter()
            .map(|row| command_row_view(&row.say.join(", "), &row.steps, row.confirm, theme))
            .collect()
    };
    let workspaces: Vec<Div> = if model.workspaces.is_empty() {
        vec![empty_row("None.", theme)]
    } else {
        model
            .workspaces
            .iter()
            .map(|window| {
                tappable_row(
                    theme,
                    None,
                    mono(
                        format!(
                            "{} · {} · {} · {}",
                            window.workspace, window.app, window.opens, window.place
                        ),
                        theme,
                    ),
                )
            })
            .collect()
    };
    page(
        "Commands",
        "voice-control-config.json. Read-only here: edit the file or use jisuno control.",
        vec![
            section("Built in", builtin, theme),
            section(
                &format!("Added by agents ({})", model.agent_commands.len()),
                agents,
                theme,
            ),
            section("Workspaces", workspaces, theme),
        ],
        theme,
    )
}

fn empty_row(text: &str, theme: &Theme) -> Div {
    tappable_row(theme, None, caption(text.to_string(), theme))
}

fn command_row_view(say: &str, steps: &str, confirm: bool, theme: &Theme) -> Div {
    let mut row = div()
        .flex()
        .items_center()
        .gap(u(12.0))
        .min_h(u(CARD_ROW_MIN_H))
        .px(u(14.0))
        .py(u(10.0))
        .child(
            div()
                .flex_1()
                .min_w(u(0.0))
                .child(body(format!("\u{201c}{say}\u{201d}"), theme)),
        )
        .child(
            div()
                .flex_1()
                .min_w(u(0.0))
                .child(caption(steps.to_string(), theme)),
        );
    if confirm {
        row = row.child(key_cap("confirm", theme));
    }
    row
}

fn appearance_pane(appearance: &AppearanceModel, theme: &Theme, on_intent: &SettingsEmit) -> Div {
    let palette = section(
        "Palette",
        vec![
            card_row(
                "Palette",
                Some("Used when appearance is fixed."),
                options(
                    &[("jisuno-dark", "Dark"), ("jisuno-light", "Light")],
                    &appearance.name,
                    theme,
                    "theme",
                    "name",
                    on_intent,
                ),
                theme,
            ),
            card_row(
                "Appearance",
                Some("System follows macOS. Fixed always uses the palette above."),
                options(
                    &[("system", "System"), ("fixed", "Fixed")],
                    &appearance.appearance,
                    theme,
                    "theme",
                    "appearance",
                    on_intent,
                ),
                theme,
            ),
        ],
        theme,
    );
    let accents = section(
        "Accents",
        vec![
            card_row(
                "Dictate accent",
                Some("Fill for dictation. Text uses a legible variant."),
                accent_value(&appearance.accent_dictate, theme),
                theme,
            ),
            card_row(
                "Command accent",
                Some("Fill for voice commands."),
                accent_value(&appearance.accent_command, theme),
                theme,
            ),
        ],
        theme,
    );
    let hud = section(
        "HUD",
        vec![
            card_row(
                "HUD style",
                Some("Island is the only style in v1."),
                mono(appearance.hud_style.clone(), theme),
                theme,
            ),
            card_row(
                "Show latency",
                Some("Milliseconds after the result line."),
                toggle(
                    appearance.show_latency,
                    theme,
                    Some(set_tap(
                        on_intent,
                        "theme",
                        "hud.show_latency",
                        serde_json::Value::Bool(!appearance.show_latency),
                    )),
                ),
                theme,
            ),
        ],
        theme,
    );
    page(
        "Appearance",
        "theme.json. Accents are fills; text uses the legible variants.",
        vec![palette, accents, hud],
        theme,
    )
}

fn accent_value(hex: &str, theme: &Theme) -> Div {
    let color = parse_hex(hex).unwrap_or(theme.palette.soft);
    div()
        .flex()
        .items_center()
        .gap(u(8.0))
        .child(swatch(color))
        .child(mono(hex.to_string(), theme))
}

fn performance_pane(model: &SettingsModel, theme: &Theme, on_intent: &SettingsEmit) -> Div {
    let mut rows = vec![div()
        .flex()
        .items_center()
        .gap(u(10.0))
        .px(u(14.0))
        .py(u(8.0))
        .child(div().w(u(300.0)).child(group_label("Metric", theme)))
        .child(div().w(u(130.0)).child(group_label("Target", theme)))
        .child(div().flex_1().child(group_label("Measured", theme)))];
    for row in &model.perf {
        rows.push(perf_row(row, theme));
    }
    let running = model.bench_running;
    page(
        "Performance",
        "Targets from jisuno.md §6 and §6.1. Measured values come from jisuno-bench on the reference Mac.",
        vec![
            section("Targets", rows, theme),
            caption(
                "Reference machine: MacBook Air M1, 8 GB, macOS 27.3. Numbers are recorded, not gated.",
                theme,
            ),
            section(
                "Benchmark",
                vec![card_row(
                    "Run jisuno-bench",
                    Some("Measures the rows above on this Mac. Nothing is simulated."),
                    button(
                        if running { "Measuring…" } else { "Run benchmark" },
                        ButtonKind::Secondary,
                        theme,
                        !running,
                        (!running).then(|| emit_tap(on_intent, SettingsIntent::RunBench)),
                    ),
                    theme,
                )],
                theme,
            ),
        ],
        theme,
    )
}

fn perf_row(row: &PerfRow, theme: &Theme) -> Div {
    let measured = row.measured.is_some();
    let mut measured_text = caption(row.measured_display().to_string(), theme);
    if measured {
        measured_text = div()
            .text_size(u(BODY.size))
            .font_family(ui_font())
            .text_color(rgb(theme.palette.text))
            .child(row.measured_display().to_string());
    }
    div()
        .flex()
        .items_center()
        .gap(u(10.0))
        .px(u(14.0))
        .py(u(7.0))
        .child(div().w(u(300.0)).child(body(row.metric.to_string(), theme)))
        .child(div().w(u(130.0)).child(mono(row.target.to_string(), theme)))
        .child(div().flex_1().child(measured_text))
}

fn files_pane(files: &[FileRow], theme: &Theme, on_intent: &SettingsEmit) -> Div {
    let rows: Vec<Div> = files
        .iter()
        .map(|file| {
            let error = file.error.is_some();
            let tone = if error { Tone::Caution } else { Tone::Ok };
            let mut row = div()
                .flex()
                .flex_col()
                .gap(u(6.0))
                .px(u(14.0))
                .py(u(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(u(12.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w(u(0.0))
                                .flex()
                                .flex_col()
                                .gap(u(2.0))
                                .child(mono(file.name.to_string(), theme))
                                .child(caption(file.path.clone(), theme)),
                        )
                        .child(badge(file.status(), tone, theme))
                        .child(button(
                            "Open",
                            ButtonKind::Secondary,
                            theme,
                            true,
                            Some(emit_tap(on_intent, SettingsIntent::OpenFile(file.name))),
                        ))
                        .child(button(
                            "Copy error",
                            ButtonKind::Secondary,
                            theme,
                            error,
                            error
                                .then(|| emit_tap(on_intent, SettingsIntent::CopyError(file.name))),
                        )),
                );
            if let Some(message) = &file.error {
                row = row.child(notice(message.clone(), Tone::Caution, theme));
            }
            row
        })
        .collect();
    page(
        "Files",
        "Files are the settings. Open one in your editor, or copy its last error.",
        vec![
            section("Config files", rows, theme),
            caption("Folder: ~/.config/jisuno/", theme),
        ],
        theme,
    )
}
