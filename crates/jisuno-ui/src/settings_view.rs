//! The Settings window view (macOS and Linux): renders a [`SettingsModel`]
//! filling its window (opens at 860 x 580 and resizes): a 208 pt sidebar on
//! `ground`, the pane on `bg`, and cards of rows built from `components`.
//! Every length is in rems (`tokens::u`), so the host's window rem size zooms
//! the whole view.
//!
//! The view emits [`SettingsIntent`]s through the callback; the host writes
//! files and feeds updated models back.

use std::rc::Rc;

use gpui::{div, prelude::*, rgb, Div, FontWeight};

use crate::components::{
    badge, body, button, caption, card, card_row, group_label, key_cap, label, link, mark_tile,
    mono, notice, page_header, progress_bar, section, segmented, status_dot, status_pill, stepper,
    swatch, tag, tappable_row, tinted, title, toggle, ButtonKind, Segment, Tap, Tone,
};
use crate::icons::{icon, Icon};
use crate::settings_model::{
    zoom_label, AudioModel, CardAction, CardDownload, CardStatus, FileRow, KeybindingRow,
    ModelCard, Pane, PerfRow, SettingsIntent, SettingsModel, ZoomChange, NEMOTRON_LATENCIES_MS,
};
use crate::speech_model::ModelId;
use crate::status_model::{Fix, ModelPresence, Need, System};
use crate::tokens::{
    parse_hex, u, ui_font, Theme, BODY, CARD_RADIUS, CARD_ROW_PAD_X, SECTION_GAP,
    SETTINGS_BODY_PAD, SETTINGS_NAV_W, SIDEBAR_ITEM_H, SIDEBAR_MARK, ZOOM_MAX, ZOOM_MIN,
};

/// Host callback: the intent plus the GPUI window and app.
pub type SettingsEmit = Rc<dyn Fn(SettingsIntent, &mut gpui::Window, &mut gpui::App)>;

/// What every pane needs: the model, the colours and the way out.
struct Ui<'a> {
    model: &'a SettingsModel,
    theme: &'a Theme,
    emit: &'a SettingsEmit,
}

impl Ui<'_> {
    fn tap(&self, intent: SettingsIntent) -> Tap {
        let emit = self.emit.clone();
        Rc::new(move |window, cx| emit(intent.clone(), window, cx))
    }

    /// A tap that writes one key of `settings.json` or `theme.json`.
    fn set(&self, file: &'static str, key: &str, value: impl Into<serde_json::Value>) -> Tap {
        self.tap(SettingsIntent::SetSetting {
            file,
            key: key.to_string(),
            value: value.into(),
        })
    }

    fn button(&self, text: &str, kind: ButtonKind, intent: SettingsIntent) -> Div {
        self.button_if(true, text, kind, intent)
    }

    fn button_if(
        &self,
        enabled: bool,
        text: &str,
        kind: ButtonKind,
        intent: SettingsIntent,
    ) -> Div {
        let tap = enabled.then(|| self.tap(intent));
        button(text, kind, self.theme, enabled, tap)
    }

    fn fix(&self, fix: Fix) -> Div {
        self.button(fix.label(), ButtonKind::Primary, SettingsIntent::Fix(fix))
    }

    /// A row, washed in the accent while the search names it.
    fn row(&self, name: &str, text: &str, control: Div) -> Div {
        let row = card_row(
            name,
            (!text.is_empty()).then_some(text),
            control,
            self.theme,
        );
        self.hit(row, &format!("{name} {text}"))
    }

    fn hit(&self, row: Div, text: &str) -> Div {
        let text = text.to_lowercase();
        let query = self.model.query.to_lowercase();
        let mut words = query.split_whitespace().filter(|w| w.len() > 1).peekable();
        if words.peek().is_some() && words.all(|word| text.contains(word)) {
            row.bg(tinted(self.theme.dictate_fill, 0.12))
        } else {
            row
        }
    }

    fn switch(&self, file: &'static str, key: &str, on: bool) -> Div {
        toggle(on, self.theme, Some(self.set(file, key, !on)))
    }

    /// A choice over string values of one file key.
    fn choice(
        &self,
        choices: &[(&str, &str)],
        current: &str,
        file: &'static str,
        key: &str,
    ) -> Div {
        let segments = choices
            .iter()
            .map(|(value, text)| {
                let selected = *value == current;
                Segment::new(
                    *text,
                    selected,
                    (!selected).then(|| self.set(file, key, *value)),
                )
            })
            .collect();
        segmented(segments, self.theme)
    }

    /// A stepper over an integer of `settings.json`.
    fn number(&self, key: &str, value: u32, text: String, range: (u32, u32), step: u32) -> Div {
        let (min, max) = range;
        let less =
            (value > min).then(|| self.set("settings", key, value.saturating_sub(step).max(min)));
        let more = (value < max).then(|| self.set("settings", key, (value + step).min(max)));
        stepper(text, self.theme, less, more)
    }

    fn page(&self, title: &str, subtitle: &str, sections: Vec<Div>) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(u(SECTION_GAP))
            .child(page_header(title, subtitle, self.theme))
            .children(sections)
    }

    fn section(&self, title: &str, rows: Vec<Div>) -> Div {
        section(title, rows, self.theme)
    }
}

/// Controls side by side at the end of a row.
fn controls() -> Div {
    div().flex().items_center().gap(u(8.0)).flex_shrink_0()
}

/// Render the Settings window. `on_intent` receives every interaction.
pub fn settings_view(model: &SettingsModel, theme: &Theme, on_intent: SettingsEmit) -> Div {
    let ui = Ui {
        model,
        theme,
        emit: &on_intent,
    };
    let pane = match model.pane {
        Pane::General => general_pane(&ui),
        Pane::Audio => audio_pane(&ui, &model.audio),
        Pane::Model => model_pane(&ui),
        Pane::Keys => keys_pane(&ui),
        Pane::Appearance => appearance_pane(&ui),
        Pane::Access => access_pane(&ui),
        Pane::Advanced => advanced_pane(&ui),
    };
    div()
        .size_full()
        .bg(rgb(theme.palette.bg))
        .flex()
        .flex_row()
        .child(sidebar(&ui))
        .child(
            div()
                .id(model.pane.title(model.status.system))
                .flex_1()
                .min_w(u(0.0))
                .h_full()
                .overflow_y_scroll()
                .px(u(SETTINGS_BODY_PAD + 4.0))
                .py(u(SETTINGS_BODY_PAD))
                .child(pane),
        )
}

fn pane_icon(pane: Pane) -> Icon {
    match pane {
        Pane::General => Icon::General,
        Pane::Audio => Icon::Microphone,
        Pane::Model => Icon::Model,
        Pane::Keys => Icon::Keys,
        Pane::Appearance => Icon::Appearance,
        Pane::Access => Icon::Access,
        Pane::Advanced => Icon::File,
    }
}

fn sidebar(ui: &Ui) -> Div {
    let (model, theme) = (ui.model, ui.theme);
    let (tone, headline) = model.status.headline();
    let header = div()
        .flex()
        .items_center()
        .gap(u(10.0))
        .px(u(4.0))
        .child(mark_tile(SIDEBAR_MARK))
        .child(
            div()
                .flex()
                .flex_col()
                .child(title("Jisuno", theme))
                .child(caption("Dictation", theme)),
        );
    let mut nav = div().flex().flex_col().gap(u(2.0)).pt(u(10.0));
    let mut found = false;
    for pane in Pane::ALL {
        if pane.matches(&model.query) {
            found = true;
            nav = nav.child(sidebar_item(ui, pane));
        }
    }
    if !found {
        nav = nav.child(
            caption(format!("No setting matches “{}”.", model.query), theme)
                .px(u(10.0))
                .py(u(8.0)),
        );
    }
    let less =
        (model.zoom > ZOOM_MIN + 1e-3).then(|| ui.tap(SettingsIntent::Zoom(ZoomChange::Out)));
    let more = (model.zoom < ZOOM_MAX - 1e-3).then(|| ui.tap(SettingsIntent::Zoom(ZoomChange::In)));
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
        .child(
            div()
                .flex()
                .px(u(2.0))
                .pt(u(10.0))
                .child(status_pill(headline, tone, theme)),
        )
        .child(search_field(ui))
        .child(nav)
        .child(div().flex_1())
        .child(
            div()
                .px(u(4.0))
                .pb(u(14.0))
                .flex()
                .items_center()
                .justify_between()
                .child(caption("Zoom", theme))
                .child(stepper(zoom_label(model.zoom), theme, less, more)),
        )
}

/// The search field. The host feeds it the keys while it is active.
fn search_field(ui: &Ui) -> Div {
    let (model, theme) = (ui.model, ui.theme);
    let border = if model.searching {
        theme.dictate_fill
    } else {
        theme.palette.border
    };
    let empty = model.query.is_empty();
    let text = if empty && !model.searching {
        body("Search settings", theme).text_color(rgb(theme.palette.soft))
    } else {
        body(model.query.clone(), theme)
    };
    let mut field = div()
        .mt(u(12.0))
        .h(u(30.0))
        .px(u(9.0))
        .flex()
        .items_center()
        .gap(u(7.0))
        .rounded(u(8.0))
        .bg(rgb(theme.palette.bg))
        .border_1()
        .border_color(rgb(border))
        .cursor_text()
        .child(icon(Icon::Search, 14.0, theme.palette.soft))
        .child(
            div()
                .flex_1()
                .min_w(u(0.0))
                .overflow_hidden()
                .flex()
                .items_center()
                .child(text)
                .children(
                    model
                        .searching
                        .then(|| div().w(u(1.0)).h(u(15.0)).bg(rgb(theme.dictate_text))),
                ),
        );
    if !empty {
        let clear = ui.tap(SettingsIntent::ClearSearch);
        field = field.child(
            div()
                .cursor_pointer()
                .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    clear(window, cx)
                })
                .child(icon(Icon::Close, 12.0, theme.palette.soft)),
        );
    }
    let focus = ui.tap(SettingsIntent::FocusSearch);
    field.on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
        focus(window, cx)
    })
}

fn sidebar_item(ui: &Ui, pane: Pane) -> Div {
    let (model, theme) = (ui.model, ui.theme);
    let selected = pane == model.pane;
    let mut item = div()
        .h(u(SIDEBAR_ITEM_H))
        .px(u(10.0))
        .flex()
        .items_center()
        .gap(u(10.0))
        .rounded(u(8.0))
        .text_size(u(BODY.size))
        .font_family(ui_font())
        .text_color(rgb(theme.palette.text));
    let glyph = if selected {
        item = item
            .bg(rgb(theme.palette.selected))
            .font_weight(FontWeight::SEMIBOLD);
        theme.dictate_text
    } else {
        let hover = tinted(theme.palette.text, 0.05);
        let tap = ui.tap(SettingsIntent::SelectPane(pane));
        item = item
            .cursor_pointer()
            .hover(move |s| s.bg(hover))
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                tap(window, cx)
            });
        theme.palette.soft
    };
    item.child(icon(pane_icon(pane), 16.0, glyph))
        .child(div().flex_1().child(pane.title(model.status.system)))
        .children(
            (pane == Pane::Access && !model.status.needs.is_empty())
                .then(|| status_dot(Tone::Warning, theme)),
        )
}

fn general_pane(ui: &Ui) -> Div {
    let general = &ui.model.general;
    let top = match ui.model.status.system {
        System::MacOs => "Notch",
        System::Omarchy | System::Linux => "Top",
    };
    let overlay = ui.section(
        "Overlay",
        vec![
            ui.row(
                "Position",
                "Where the overlay shows while you speak.",
                ui.choice(
                    &[
                        ("caret", "Text cursor"),
                        ("notch", top),
                        ("cursor", "Mouse"),
                        ("off", "Off"),
                    ],
                    &general.hud,
                    "settings",
                    "hud",
                ),
            ),
            ui.row(
                "Live text",
                "Words appear as you speak.",
                ui.switch("settings", "partials", general.partials),
            ),
            ui.row(
                "Show how sure Jisuno is",
                "A score on the overlay. Slightly unsure words turn yellow, very unsure words red.",
                ui.switch("settings", "hud_confidence", general.hud_confidence),
            ),
        ],
    );
    let edit = |name: String, button: &str, key: &'static str| {
        controls().child(caption(name, ui.theme)).child(ui.button(
            button,
            ButtonKind::Secondary,
            SettingsIntent::EditSetting(key),
        ))
    };
    let apps = if general.insert_type_apps.is_empty() {
        "None".to_string()
    } else {
        general.insert_type_apps.join(", ")
    };
    let words = match general.dictionary_words {
        0 => "No words".to_string(),
        1 => "1 word".to_string(),
        n => format!("{n} words"),
    };
    let insert = ui.section(
        "Insert text",
        vec![
            ui.row(
                "Insert by",
                "Paste keeps your clipboard. Type is the fallback.",
                ui.choice(
                    &[("paste", "Paste"), ("type", "Type")],
                    &general.insert,
                    "settings",
                    "insert",
                ),
            ),
            ui.row(
                "Apps that take typing",
                "Apps that only accept typed text.",
                edit(apps, "Edit", "insert_type_apps"),
            ),
            ui.row(
                "Dictionary",
                "Fix words Jisuno gets wrong, like “jisu no” to “Jisuno”.",
                edit(words, "Edit", "dictionary"),
            ),
            ui.row(
                "Restore clipboard",
                "Put back what you copied after a paste.",
                ui.switch("settings", "restore_clipboard", general.restore_clipboard),
            ),
        ],
    );
    let limit = general.dictation_limit_s;
    let session = ui.section(
        "Session",
        vec![
            ui.row(
                "Dictation limit",
                "Stops after this long. The last 15 s count down.",
                ui.number(
                    "dictation_limit_s",
                    limit,
                    format!("{limit} s"),
                    (10, 600),
                    10,
                ),
            ),
            ui.row(
                "Sounds",
                "Short tone on start, stop and cancel.",
                ui.switch("settings", "sounds", general.sounds),
            ),
            ui.row(
                "Start at login",
                "Start Jisuno when you log in.",
                ui.switch("settings", "login_item", general.login_item),
            ),
        ],
    );
    ui.page(
        "General",
        "Changes save at once.",
        vec![overlay, insert, session],
    )
}

fn audio_pane(ui: &Ui, audio: &AudioModel) -> Div {
    let theme = ui.theme;
    let device_row = |device: &str, connected: bool| {
        let selected = device == audio.input_device;
        let name = if device == "system" {
            "System input"
        } else {
            device
        };
        let mut content = div()
            .flex()
            .flex_1()
            .items_center()
            .justify_between()
            .child(body(name.to_string(), theme));
        if selected {
            let (word, color) = if connected {
                ("In use", theme.dictate_text)
            } else {
                ("Not connected", theme.palette.soft)
            };
            content = content.child(label(word, theme).text_color(rgb(color)));
        }
        let tap = (!selected).then(|| ui.set("settings", "input_device", device));
        tappable_row(theme, tap, content)
    };
    let mut rows: Vec<Div> = audio
        .devices
        .iter()
        .map(|device| device_row(device, true))
        .collect();
    let missing = audio.missing_device_note();
    if missing.is_some() {
        rows.push(device_row(&audio.input_device, false));
    }
    let mut sections = vec![ui.section("Microphone", rows)];
    if let Some(warning) = audio.bluetooth_warning() {
        sections.push(notice(warning, Tone::Warning, theme));
    }
    if let Some(note) = missing {
        sections.push(notice(note, Tone::Caution, theme));
    }
    let mut test = controls();
    if let Some(level) = audio.test_level {
        let percent = (level.clamp(0.0, 1.0) * 100.0) as u32;
        test = test.child(div().w(u(120.0)).child(progress_bar(percent, theme)));
    }
    sections.push(ui.section(
        "Check",
        vec![ui.row(
            "Test the microphone",
            "Shows the level for two seconds. Nothing is recorded.",
            test.child(ui.button_if(
                audio.test_level.is_none(),
                "Test",
                ButtonKind::Secondary,
                SettingsIntent::TestMicrophone,
            )),
        )],
    ));
    ui.page(
        "Audio",
        "If a saved microphone is missing, Jisuno uses the system input and says so.",
        sections,
    )
}

fn model_card(ui: &Ui, card: &ModelCard) -> Div {
    let theme = ui.theme;
    let id = card.id;
    let (text, kind, intent) = match card.action() {
        CardAction::Download => (
            "Download",
            ButtonKind::Primary,
            SettingsIntent::DownloadModel(id),
        ),
        CardAction::Use => (
            "Use",
            ButtonKind::Secondary,
            SettingsIntent::SelectModel(id),
        ),
        CardAction::Remove => (
            "Remove",
            ButtonKind::Destructive,
            SettingsIntent::RemoveModel(id),
        ),
        CardAction::Cancel | CardAction::Cancelling => (
            card.action().label(),
            ButtonKind::Secondary,
            SettingsIntent::CancelDownload(id),
        ),
    };
    let mut names = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(u(6.0))
        .child(label(id.name(), theme));
    if id == ModelId::ALL[0] {
        names = names.child(badge("Default", Tone::Accent, theme));
    }
    names = names.children(card.tags.iter().map(|name| tag(name.clone(), theme)));
    let running = match card.download {
        CardDownload::Running(percent) => Some(percent),
        _ => None,
    };
    let problem = card.failure_line().or_else(|| card.notice.clone());
    let left = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(u(0.0))
        .gap(u(4.0))
        .child(names)
        .child(caption(id.description(), theme))
        .children(running.map(|percent| div().pt(u(4.0)).child(progress_bar(percent, theme))))
        .children(problem.map(|text| notice(text, Tone::Caution, theme)));
    let state = match (running, card.status) {
        (Some(percent), _) => Some(badge(format!("{percent}%"), Tone::Warning, theme)),
        (None, CardStatus::NotDownloaded) => None,
        (None, CardStatus::Loaded) => Some(badge("In memory", Tone::Ok, theme)),
        (None, CardStatus::Downloaded) => Some(badge("Downloaded", Tone::Soft, theme)),
    };
    let right = div()
        .flex()
        .flex_col()
        .items_end()
        .gap(u(8.0))
        .flex_shrink_0()
        .children(state)
        .child(ui.button_if(card.action_enabled(), text, kind, intent));
    let (border, fill) = if card.selected {
        (theme.dictate_fill, theme.palette.selected)
    } else {
        (theme.palette.border, theme.palette.panel)
    };
    div()
        .flex()
        .items_center()
        .gap(u(16.0))
        .px(u(14.0))
        .py(u(12.0))
        .rounded(u(CARD_RADIUS))
        .border_1()
        .border_color(rgb(border))
        .bg(rgb(fill))
        .child(left)
        .child(right)
}

fn model_pane(ui: &Ui) -> Div {
    let (model, theme) = (&ui.model.model, ui.theme);
    let cards = div()
        .flex()
        .flex_col()
        .gap(u(8.0))
        .child(group_label("Speech models", theme))
        .children(model.cards.iter().map(|card| model_card(ui, card)));
    let mut sections = vec![cards];
    if let Some(chosen) = model.latency_ms {
        let segments = NEMOTRON_LATENCIES_MS
            .into_iter()
            .map(|ms| {
                let selected = ms == chosen;
                Segment::new(
                    format!("{ms} ms"),
                    selected,
                    (!selected).then(|| ui.tap(SettingsIntent::SetLatency(ms))),
                )
            })
            .collect();
        // Word error rates from NVIDIA's model card.
        sections.push(ui.section(
            "Streaming delay",
            vec![ui.row(
                "Delay",
                "Shorter shows words sooner. Longer makes fewer mistakes: 8.4, 7.7, 7.1 and 6.9% word errors.",
                segmented(segments, theme),
            )],
        ));
    }
    let idle = model.unload_after_idle_min;
    let idle_text = if idle == 0 {
        "never".to_string()
    } else {
        format!("{idle} min")
    };
    let presence = ui.model.status.model;
    let state = match presence {
        ModelPresence::Warm => "In memory",
        ModelPresence::Loading => "Loading",
        ModelPresence::Cold => "Not in memory",
        _ => "Not downloaded",
    };
    sections.push(ui.section(
        "Memory",
        vec![
            ui.row(
                "Load",
                "On first use, or when you log in.",
                ui.choice(
                    &[("on_demand", "First use"), ("at_login", "At login")],
                    &model.load_policy,
                    "settings",
                    "model_load",
                ),
            ),
            ui.row(
                "Unload after idle",
                "Frees about 0.9 GB.",
                ui.number("unload_after_idle_min", idle, idle_text, (0, 240), 1),
            ),
            ui.row(
                state,
                "",
                controls()
                    .child(ui.button_if(
                        presence == ModelPresence::Cold,
                        "Load now",
                        ButtonKind::Secondary,
                        SettingsIntent::WarmModel,
                    ))
                    .child(ui.button_if(
                        presence == ModelPresence::Warm,
                        "Unload now",
                        ButtonKind::Secondary,
                        SettingsIntent::UnloadModel,
                    )),
            ),
        ],
    ));
    ui.page("Model", "One model is in memory at a time.", sections)
}

fn keys_pane(ui: &Ui) -> Div {
    let system = ui.model.status.system;
    let rows = ui.model.keys.iter().map(|row| key_row(ui, row)).collect();
    let mut sections = vec![card(rows, ui.theme)];
    if system != System::MacOs {
        sections.push(div().flex().child(ui.button(
            "Open keybindings.json",
            ButtonKind::Secondary,
            SettingsIntent::OpenFile("keybindings.json"),
        )));
    }
    let subtitle = match system {
        System::MacOs => "Click a key, then press the new one. Esc cancels.",
        System::Omarchy => {
            "Omarchy owns the keys. Change them in keybindings.json and Jisuno updates Omarchy."
        }
        System::Linux => {
            "Hyprland owns the keys. Change them in keybindings.json and Jisuno updates Hyprland."
        }
    };
    ui.page("Keys", subtitle, sections)
}

fn key_row(ui: &Ui, row: &KeybindingRow) -> Div {
    let theme = ui.theme;
    let command = row.command;
    let recording = ui
        .model
        .recording
        .as_ref()
        .filter(|recording| recording.command == command);
    let text = recording.map_or_else(|| row.key_display(), |r| r.live_display.clone());
    let mut cap = key_cap(text, theme).min_h(u(26.0)).px(u(10.0));
    let mut control = controls();
    if ui.model.status.system == System::MacOs {
        if row.is_custom() && recording.is_none() {
            control = control.child(link(
                "Reset",
                theme,
                ui.tap(SettingsIntent::ResetBinding(command)),
            ));
        }
        let tap = ui.tap(SettingsIntent::StartRecording(command));
        cap = cap
            .cursor_pointer()
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                tap(window, cx)
            });
    }
    if recording.is_some() {
        cap = cap
            .border_color(rgb(theme.dictate_fill))
            .text_color(rgb(theme.dictate_text));
    }
    let (name, when) = row.words();
    let mut root = div()
        .flex()
        .flex_col()
        .child(ui.row(name, when, control.child(cap)));
    let under = |child: Div| div().px(u(CARD_ROW_PAD_X)).pb(u(11.0)).child(child);
    if let Some((_, owner)) = recording.and_then(|recording| recording.conflict.as_ref()) {
        let (owner, _) = KeybindingRow {
            command: *owner,
            key: None,
            when: None,
        }
        .words();
        root = root.child(under(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(body(format!("Already used for {owner}"), theme))
                .child(
                    controls()
                        .child(ui.button(
                            "Use it here",
                            ButtonKind::Primary,
                            SettingsIntent::ReplaceBinding,
                        ))
                        .child(ui.button(
                            "Cancel",
                            ButtonKind::Secondary,
                            SettingsIntent::CancelRecording,
                        )),
                ),
        ));
    }
    for (note, tone) in [
        (&ui.model.key_error, Tone::Caution),
        (&ui.model.key_warning, Tone::Warning),
    ] {
        if let Some((_, text)) = note.as_ref().filter(|(owner, _)| *owner == command) {
            root = root.child(under(notice(text.clone(), tone, theme)));
        }
    }
    root
}

fn appearance_pane(ui: &Ui) -> Div {
    let (appearance, theme) = (&ui.model.appearance, ui.theme);
    let system = appearance.appearance == "system";
    let follow = ui.set(
        "theme",
        "appearance",
        if system { "fixed" } else { "system" },
    );
    let accent = parse_hex(&appearance.accent_dictate).unwrap_or(theme.palette.soft);
    ui.page(
        "Appearance",
        "The overlay is always dark, so it reads on any app.",
        vec![
            ui.section(
                "Theme",
                vec![
                    ui.row(
                        "Follow the system",
                        "Light by day, dark by night, as your system does.",
                        toggle(system, theme, Some(follow)),
                    ),
                    ui.row(
                        "Palette",
                        "Used when Jisuno does not follow the system.",
                        ui.choice(
                            &[("jisuno-dark", "Dark"), ("jisuno-light", "Light")],
                            &appearance.name,
                            "theme",
                            "name",
                        ),
                    ),
                ],
            ),
            ui.section(
                "Overlay",
                vec![
                    ui.row(
                        "Accent",
                        "Used while you dictate. Change it in theme.json.",
                        controls()
                            .child(swatch(accent))
                            .child(mono(appearance.accent_dictate.clone(), theme)),
                    ),
                    ui.row(
                        "Show time taken",
                        "Milliseconds on the Inserted message.",
                        ui.switch("theme", "hud.show_latency", appearance.show_latency),
                    ),
                ],
            ),
        ],
    )
}

fn access_pane(ui: &Ui) -> Div {
    let status = &ui.model.status;
    let theme = ui.theme;
    let need = |matches: fn(&Need) -> bool| status.needs.iter().find(|need| matches(need));
    let state = |need: Option<&Need>, word: &str| match need {
        Some(need) => ui.fix(need.fix()),
        None => badge(word, Tone::Ok, theme),
    };
    let setup = ui.row(
        "Setup",
        "See the first-run steps again.",
        ui.button(
            "Open setup",
            ButtonKind::Secondary,
            SettingsIntent::OpenSetup,
        ),
    );
    if status.system == System::MacOs {
        let rows = vec![
            ui.row(
                "Microphone",
                "Hears you while you hold the key.",
                state(need(|n| matches!(n, Need::Microphone { .. })), "Allowed"),
            ),
            ui.row(
                "Accessibility",
                "Sees the hold key and types your words.",
                state(need(|n| *n == Need::Accessibility), "Allowed"),
            ),
        ];
        let off = ui.row(
            "Turn one off",
            "Quit Jisuno first, then switch it off in System Settings.",
            ui.button(
                "Open System Settings",
                ButtonKind::Secondary,
                SettingsIntent::Fix(Fix::MicrophoneSettings),
            ),
        );
        return ui.page(
            "Permissions",
            "Jisuno needs two. It asks for each one only when you press its button.",
            vec![
                card(rows, theme),
                ui.section("Good to know", vec![off, setup]),
            ],
        );
    }
    let omarchy = status.system == System::Omarchy;
    let key = status.dictate_key.as_deref().unwrap_or("No key");
    let taken = need(|n| matches!(n, Need::DictationKey { .. }));
    let text = match taken {
        Some(Need::DictationKey { other: Some(other) }) => format!("{other} has it now."),
        Some(_) => format!("{key} does not reach Jisuno yet."),
        None => format!("{key} goes to Jisuno."),
    };
    let mut key_control = controls().child(state(taken, "Connected"));
    if omarchy && taken.is_none() {
        key_control = key_control.child(ui.button(
            "Undo",
            ButtonKind::Secondary,
            SettingsIntent::UndoConnect,
        ));
    }
    let tools = if omarchy {
        "wtype and wl-clipboard. Omarchy includes both."
    } else {
        "wtype and wl-clipboard."
    };
    let rows = vec![
        ui.row("Dictation key", &text, key_control),
        ui.row(
            "Text tools",
            tools,
            state(need(|n| *n == Need::TextTools), "Found"),
        ),
        ui.row(
            "Microphone",
            "Linux does not ask. Pick the device in Audio.",
            div(),
        ),
    ];
    let (name, subtitle) = if omarchy {
        (
            "Omarchy",
            "Jisuno is Omarchy's dictation tool while it is connected.",
        )
    } else {
        ("Hyprland", "Hyprland sends the dictation key to Jisuno.")
    };
    ui.page(
        name,
        subtitle,
        vec![card(rows, theme), ui.section("Good to know", vec![setup])],
    )
}

fn advanced_pane(ui: &Ui) -> Div {
    let theme = ui.theme;
    let files = ui
        .model
        .files
        .iter()
        .map(|file| file_row(ui, file))
        .collect();
    let mut perf = vec![perf_line(
        group_label("What", theme),
        group_label("Target", theme),
        group_label("This computer", theme),
    )];
    perf.extend(ui.model.perf.iter().map(|row| perf_row(row, theme)));
    let running = ui.model.bench_running;
    let mut measure = div().flex().flex_col().child(ui.row(
        "Measure this computer",
        "Runs jisuno-bench.",
        ui.button_if(
            !running,
            if running { "Measuring…" } else { "Measure" },
            ButtonKind::Secondary,
            SettingsIntent::RunBench,
        ),
    ));
    if let Some(error) = &ui.model.bench_error {
        measure = measure.child(div().px(u(CARD_ROW_PAD_X)).pb(u(11.0)).child(notice(
            error.clone(),
            Tone::Caution,
            theme,
        )));
    }
    perf.push(measure);
    ui.page(
        "Advanced",
        "For people who like files and numbers.",
        vec![
            ui.section("Settings files", files),
            ui.section("Speed targets", perf),
            caption(format!("Jisuno {}", env!("CARGO_PKG_VERSION")), theme),
        ],
    )
}

fn file_row(ui: &Ui, file: &FileRow) -> Div {
    let state = if file.error.is_some() {
        badge("Error", Tone::Caution, ui.theme)
    } else {
        badge("OK", Tone::Ok, ui.theme)
    };
    let row = ui.row(
        file.title,
        &file.path,
        controls().child(state).child(ui.button(
            "Open",
            ButtonKind::Secondary,
            SettingsIntent::OpenFile(file.name),
        )),
    );
    match &file.error {
        Some(error) => div().flex().flex_col().child(row).child(
            div().px(u(CARD_ROW_PAD_X)).pb(u(11.0)).child(notice(
                error.clone(),
                Tone::Caution,
                ui.theme,
            )),
        ),
        None => row,
    }
}

fn perf_row(row: &PerfRow, theme: &Theme) -> Div {
    perf_line(
        body(row.what, theme),
        mono(row.target, theme),
        match &row.measured {
            Some(value) => mono(value.clone(), theme),
            None => caption("not measured", theme),
        },
    )
}

fn perf_line(what: Div, target: Div, measured: Div) -> Div {
    div()
        .flex()
        .items_center()
        .gap(u(10.0))
        .px(u(CARD_ROW_PAD_X))
        .py(u(7.0))
        .child(what.flex_1().min_w(u(0.0)))
        .child(target.w(u(90.0)))
        .child(measured.w(u(130.0)))
}
