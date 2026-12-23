//! The HUD pill view (macOS and Linux): renders a [`HudState`] as the floating
//! capsule of spec A (52 pt row, 44 pt chip, live text below a row).
//!
//! The pill is always dark, whatever the palette (§1.1). The level bars redraw
//! with the state; only the working ring turns by itself. The view takes its
//! families from [`ui_font`] and [`mono_font`]: SF Pro / SF Mono on macOS,
//! Inter / JetBrains Mono on Linux. [`load_system_fonts`] reads the macOS
//! faces from `/System/Library/Fonts` at startup, since no font files ship
//! with the app; on Linux it loads nothing.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    canvas, div, font, hsla, linear_color_stop, linear_gradient, point, prelude::*, px, rgb,
    AnyWindowHandle, App, Bounds, BoxShadow, Context, DefiniteLength, Div, Font, FontWeight, Hsla,
    Pixels, ScrollHandle, StyledText, TextRun, UnderlineStyle, Window, WindowHandle,
};

/// Load the macOS system faces at runtime: SF Pro (`SFNS.ttf`) and SF Mono
/// (`SFNSMono.ttf`) from `/System/Library/Fonts`. No font files ship with
/// the app (§1.2); the faces are read from the running system instead.
///
/// The app shell calls this once before opening windows (the snapshots do
/// the same). Belt and braces next to the `font-kit` platform feature:
/// without that feature gpui renders no text at all, and without loaded
/// faces it depends on CoreText enumeration alone.
pub fn load_system_fonts(cx: &mut App) -> anyhow::Result<()> {
    if !cfg!(target_os = "macos") {
        // Linux: the families (Inter, JetBrains Mono) resolve through
        // fontconfig, so there is nothing to read here.
        let _ = cx;
        return Ok(());
    }
    use std::borrow::Cow;
    let mut data = Vec::new();
    for path in [
        "/System/Library/Fonts/SFNS.ttf",
        "/System/Library/Fonts/SFNSMono.ttf",
    ] {
        match std::fs::read(path) {
            Ok(bytes) => data.push(Cow::Owned(bytes)),
            Err(error) => eprintln!("jisuno-ui: cannot read {path}: {error}"),
        }
    }
    if data.is_empty() {
        anyhow::bail!("jisuno-ui: no system fonts loaded");
    }
    cx.text_system()
        .add_fonts(data)
        .map_err(|error| anyhow::anyhow!("jisuno-ui: add_fonts: {error}"))
}

use crate::components::tinted as tint;
use crate::hud_model::{
    badge_text, history_bar_heights, render_model, wave_alpha, wave_height, word_spans, HudAccent,
    HudOrb, HudState, Listening, SpanStyle, WordSpan, LIVE_TAIL_CHARS, WAVE_BARS, WAVE_MIN_H,
};
use crate::icons::{icon, spinner, Icon};
use crate::status_model::Fix;
use crate::tokens::{
    mono_font, ui_font, BODY, CAPTION, GRID, HUD_BADGE_H, HUD_BAR_H, HUD_CHIP_H, HUD_CHIP_ORB,
    HUD_FIX_H, HUD_LOAD_BOTTOM, HUD_LOAD_INSET, HUD_MAX_W, HUD_ORB, HUD_PILL_MIN_W, HUD_PILL_PAD_L,
    HUD_PILL_PAD_R, HUD_PILL_TOP_GAP, HUD_ROW_H, HUD_SHADOW_ALPHA, HUD_TEXT_MAX_W, HUD_TEXT_RADIUS,
    HUD_TOKENS, HUD_TRANSCRIPT_MAX_H, HUD_WAVE_BAR_W, HUD_WAVE_GAP, HUD_WINDOW_H, HUD_WINDOW_W,
};

/// Called when the fix button on a problem is pressed. The app performs it.
pub type FixCallback = Rc<dyn Fn(Fix, &mut Window, &mut App)>;

/// Show `state` in the open HUD window, the one window the app keeps for a
/// whole session: states change in place, so no second pill ever fades in
/// over the first. Shared by the macOS panel and the Linux layer surface.
pub fn present_in_hud_window(
    handle: AnyWindowHandle,
    state: HudState,
    cx: &mut App,
) -> anyhow::Result<()> {
    let handle: WindowHandle<HudView> = handle
        .downcast()
        .ok_or_else(|| anyhow::anyhow!("HUD window changed type"))?;
    handle.update(cx, |view, _, cx| {
        view.set_state(state, cx);
    })?;
    Ok(())
}

/// Close the HUD window, if it is still open.
pub fn close_hud_window(handle: AnyWindowHandle, cx: &mut App) {
    if let Some(typed) = handle.downcast::<HudView>() {
        let _ = typed.update(cx, |_, window, _| {
            window.remove_window();
        });
    }
}

/// How the HUD window lays out its pill: the transcript column's width (the
/// app picks it from the display's size) and which window edge the pill
/// hugs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudLayout {
    /// Width of the live transcript column, in points.
    pub text_w: f32,
    /// The window sits above the line being typed: the pill hugs the
    /// window's bottom edge, nearest the line, instead of its top.
    pub anchor_bottom: bool,
}

impl Default for HudLayout {
    fn default() -> Self {
        Self {
            text_w: HUD_TEXT_MAX_W,
            anchor_bottom: false,
        }
    }
}

impl HudLayout {
    /// The HUD window size for this layout: the transcript column plus the
    /// pill's padding and room for the glow, as `HUD_WINDOW_W` is for the
    /// default column.
    pub fn window_size(&self) -> (f32, f32) {
        (self.text_w + (HUD_WINDOW_W - HUD_TEXT_MAX_W), HUD_WINDOW_H)
    }
}

/// A HUD pill showing one state at a time (§3.2). The app keeps one window
/// per session and replaces the state in place.
pub struct HudView {
    state: HudState,
    on_fix: Option<FixCallback>,
    /// The live transcript's scroll position.
    transcript: ScrollHandle,
    /// Keep the newest words in view. Off once the user scrolls back; on
    /// again when they scroll to the bottom or a new session starts.
    follow: bool,
    /// The pill's bounds in window coordinates, from the last paint: the
    /// only part of the window that takes the mouse (macOS hit testing, the
    /// Linux input region).
    pill_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    /// The pill bounds last sent as the surface's input region (Linux).
    input_region: Option<Bounds<Pixels>>,
    layout: HudLayout,
}

impl HudView {
    /// `on_fix` receives the presses of the fix button.
    pub fn new(state: HudState, on_fix: Option<FixCallback>) -> Self {
        Self {
            state,
            on_fix,
            transcript: ScrollHandle::new(),
            follow: true,
            pill_bounds: Rc::new(Cell::new(None)),
            input_region: None,
            layout: HudLayout::default(),
        }
    }

    /// Start with `layout` instead of the default one.
    pub fn with_layout(mut self, layout: HudLayout) -> Self {
        self.layout = layout;
        self
    }

    /// Lay the pill out for `layout` (column width, anchored edge).
    pub fn set_layout(&mut self, layout: HudLayout, cx: &mut Context<Self>) {
        if self.layout != layout {
            self.layout = layout;
            cx.notify();
        }
    }

    /// The current layout.
    pub fn layout(&self) -> HudLayout {
        self.layout
    }

    /// Replace the shown state. A state without a transcript (decoding, a
    /// result, an error) ends the session's scroll position, so the next
    /// session starts at its newest words.
    pub fn set_state(&mut self, state: HudState, cx: &mut Context<Self>) {
        if state.listening().and_then(Listening::text).is_none() {
            self.follow = true;
            self.transcript = ScrollHandle::new();
        }
        self.state = state;
        cx.notify();
    }

    /// The pill's bounds in window coordinates from the last paint, if it
    /// has been painted: the window takes mouse input only there.
    pub fn pill_bounds(&self) -> Option<Bounds<Pixels>> {
        self.pill_bounds.get()
    }

    /// The pill's painted bounds when they differ from the input region last
    /// sent for them, recording them as sent; `None` when nothing changed or
    /// the pill has not been painted yet. The Linux layer surface sets its
    /// input region from this (`hud_layer::sync_hud_input_region`).
    pub fn take_input_region_change(&mut self) -> Option<Bounds<Pixels>> {
        let bounds = self.pill_bounds.get()?;
        if self.input_region == Some(bounds) {
            return None;
        }
        self.input_region = Some(bounds);
        Some(bounds)
    }
}

impl Render for HudView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        // Follow the newest words unless the user scrolled back (read from
        // the last layout); scrolling back to the bottom resumes following.
        let max = self.transcript.max_offset().y;
        if max > px(0.0) {
            self.follow = self.transcript.offset().y <= -(max - px(FOLLOW_SLACK));
        }
        if self.follow {
            self.transcript.scroll_to_bottom();
        }
        let scroll = TranscriptScroll {
            handle: self.transcript.clone(),
            text_w: self.layout.text_w,
        };
        let bounds_cell = self.pill_bounds.clone();
        let island = hud_island(&self.state, self.on_fix.as_ref(), &scroll).child(
            canvas(
                move |bounds, _, _| bounds_cell.set(Some(bounds)),
                |_, _, _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        );
        // Transparent margins around the pill: the window is the fixed
        // HUD_WINDOW size, the pill sizes to its content and the rest shows
        // the desktop through (the window background is transparent). Above
        // the caret's line the pill sits at the bottom, nearest the line.
        let root = div().size_full().flex().flex_col().items_center();
        let root = if self.layout.anchor_bottom {
            root.justify_end().pb(px(HUD_PILL_TOP_GAP))
        } else {
            root
        };
        root.child(island.flex_none())
    }
}

/// How close to the bottom (px) still counts as following the newest words.
const FOLLOW_SLACK: f32 = 6.0;

/// The live transcript's scroll state, owned by the [`HudView`].
struct TranscriptScroll {
    handle: ScrollHandle,
    /// Width of the transcript column ([`HudLayout::text_w`]).
    text_w: f32,
}

/// The accent colour of a model accent (the HUD tokens, always dark).
fn accent_colour(accent: HudAccent) -> u32 {
    match accent {
        HudAccent::Dictate => HUD_TOKENS.dictate,
        HudAccent::Ok => HUD_TOKENS.ok,
        HudAccent::Error => HUD_TOKENS.err,
        HudAccent::Neutral => HUD_TOKENS.text,
        HudAccent::Processing => HUD_TOKENS.processing,
    }
}

/// The glow colour: the state colour, the soft text grey when neutral.
fn glow_colour(accent: HudAccent) -> u32 {
    match accent {
        HudAccent::Neutral => HUD_TOKENS.soft,
        other => accent_colour(other),
    }
}

/// The pill capsule: dark glass, a 1 px white rim, the drop shadow and the
/// state glow (spec A). `radius` is half the row height, or 22 with text.
fn pill(radius: f32, glow: u32, max_w: f32) -> Div {
    div()
        .relative()
        .mt(px(HUD_PILL_TOP_GAP))
        .min_w(px(HUD_PILL_MIN_W))
        .max_w(px(max_w))
        .flex()
        .flex_col()
        .rounded(px(radius))
        .bg(tint(HUD_TOKENS.bg, HUD_TOKENS.bg_alpha))
        .border_1()
        .border_color(hsla(0.0, 0.0, 1.0, HUD_TOKENS.rim_alpha))
        .shadow(vec![
            BoxShadow {
                color: hsla(0.0, 0.0, 0.0, HUD_SHADOW_ALPHA),
                offset: point(px(0.0), px(8.0)),
                blur_radius: px(24.0),
                spread_radius: px(0.0),
                inset: false,
            },
            BoxShadow {
                color: Hsla::from(tint(glow, HUD_TOKENS.glow_alpha)),
                offset: point(px(0.0), px(0.0)),
                blur_radius: px(22.0),
                spread_radius: px(0.0),
                inset: false,
            },
        ])
}

/// The mic glyph: a capsule, a U arc and a stem, white (spec A).
fn mic_glyph() -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .child(
            div()
                .w(px(8.0))
                .h(px(12.0))
                .rounded_full()
                .bg(rgb(0xffffff)),
        )
        .child(
            div()
                .w(px(12.0))
                .h(px(6.0))
                .border_2()
                .border_t_0()
                .rounded_b(px(6.0))
                .border_color(rgb(0xffffff)),
        )
        .child(div().w(px(2.0)).h(px(3.0)).bg(rgb(0xffffff)))
}

/// Border width of the ring orbs.
const RING_BORDER: f32 = 2.0;

/// The state orb (36 pt in a row, 28 pt in a chip): a violet disc with the
/// microphone while recording, a ring with a turning arc while working, a
/// green disc when done, and a red ring for a problem or a cancel.
fn orb_view(kind: HudOrb, size: f32, accent: u32) -> Div {
    let t = HUD_TOKENS;
    let base = div()
        .relative()
        .size(px(size))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .flex_none();
    let glyph = (size * 0.58).round();
    let ring = |base: Div, colour: u32| {
        base.bg(rgb(t.chip))
            .border_2()
            .border_color(tint(colour, 0.45))
    };
    match kind {
        HudOrb::Mic => base
            .bg(linear_gradient(
                135.0,
                linear_color_stop(rgb(t.dictate_deep), 0.0),
                linear_color_stop(rgb(t.dictate), 1.0),
            ))
            .child(mic_glyph()),
        // The arc lies on the ring's border: absolute children are placed
        // inside the parent's border, so it moves out by one border width.
        HudOrb::Ring => ring(base, accent).child(
            div()
                .absolute()
                .top(px(-RING_BORDER))
                .left(px(-RING_BORDER))
                .child(spinner(size, accent)),
        ),
        HudOrb::Done => base.bg(rgb(t.ok)).child(icon(Icon::Check, glyph, t.bg)),
        HudOrb::Error => ring(base, t.err).child(icon(Icon::Alert, glyph, t.err)),
        HudOrb::Cancel => ring(base, t.err).child(icon(Icon::Close, glyph, t.err)),
    }
}

/// The waveform: 13 bars, 3 pt wide (spec A). `bars` is the (height pt,
/// alpha) of each bar, left to right.
fn wave(bars: Vec<(f32, f32)>, colour: u32) -> Div {
    let bars: Vec<Div> = bars
        .into_iter()
        .map(|(height, alpha)| {
            div()
                .w(px(HUD_WAVE_BAR_W))
                .h(px(height))
                .rounded(px(HUD_WAVE_BAR_W / 2.0))
                .bg(tint(colour, alpha))
        })
        .collect();
    div()
        .flex()
        .items_center()
        .gap(px(HUD_WAVE_GAP))
        .children(bars)
}

/// The meta line: MICRO soft, the countdown in text colour (spec A).
fn meta(text: &str, countdown: bool) -> Div {
    div()
        .text_size(px(11.5))
        .font_family(ui_font())
        .text_color(rgb(if countdown {
            HUD_TOKENS.text
        } else {
            HUD_TOKENS.soft
        }))
        .whitespace_nowrap()
        .child(text.to_string())
}

/// The state label: body, semibold, hud.text.
fn label(text: &str) -> Div {
    div()
        .text_size(px(BODY.size))
        .font_weight(FontWeight::SEMIBOLD)
        .font_family(ui_font())
        .text_color(rgb(HUD_TOKENS.text))
        .child(text.to_string())
}

/// The score badge: a neutral 22 pt pill. The words carry the colour.
fn badge(confidence: f32) -> Div {
    div()
        .h(px(HUD_BADGE_H))
        .px(px(8.0))
        .rounded(px(HUD_BADGE_H / 2.0))
        .flex()
        .items_center()
        .flex_none()
        .bg(rgb(HUD_TOKENS.chip))
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .font_family(mono_font())
        .text_color(rgb(HUD_TOKENS.text))
        .child(badge_text(confidence))
}

/// The one button of the overlay: it fixes the problem on the line.
fn fix_button(label: &'static str, fix: Fix, on_fix: Option<&FixCallback>) -> Div {
    let mut el = div()
        .h(px(HUD_FIX_H))
        .px(px(12.0))
        .ml(px(4.0))
        .rounded(px(HUD_FIX_H / 2.0))
        .flex()
        .items_center()
        .flex_none()
        .bg(rgb(HUD_TOKENS.text))
        .text_size(px(12.5))
        .font_weight(FontWeight::SEMIBOLD)
        .font_family(ui_font())
        .text_color(rgb(HUD_TOKENS.on_light))
        .child(label);
    if let Some(callback) = on_fix {
        let callback = Rc::clone(callback);
        el = el
            .cursor_pointer()
            .hover(|s| s.bg(rgb(0xffffff)))
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                callback(fix, window, cx)
            });
    }
    el
}

/// The waveform bars, (height pt, alpha) left to right: the level history when
/// there is one, else the current level with a fixed shape; a flat dotted
/// line while the text is worked out.
fn wave_bars(listening: Option<&Listening>) -> Vec<(f32, f32)> {
    match listening {
        None => vec![(WAVE_MIN_H, 0.4); WAVE_BARS],
        Some(listening) if listening.level_history.is_empty() => (0..WAVE_BARS)
            .map(|index| (wave_height(listening.level, index), wave_alpha(index)))
            .collect(),
        Some(listening) => history_bar_heights(&listening.level_history)
            .into_iter()
            .enumerate()
            .map(|(index, height)| (height, wave_alpha(index)))
            .collect(),
    }
}

/// Live text: sure words white, the tail that may still change soft and
/// italic, slightly unsure words yellow, very unsure words red and underlined,
/// and the caret in the state colour. One styled run per span, so the text
/// wraps as a paragraph (the caret ends the last run).
fn live_text(spans: &[WordSpan], caret: u32) -> Div {
    let mut text = String::new();
    let mut runs: Vec<TextRun> = Vec::new();
    for span in spans {
        let plain = font(ui_font());
        let (run_font, color, underline) = match span.style {
            SpanStyle::Settled => (plain, rgb(HUD_TOKENS.text), None),
            SpanStyle::Provisional => (plain.italic(), rgb(HUD_TOKENS.soft), None),
            SpanStyle::Unsure => (plain, rgb(HUD_TOKENS.unsure), None),
            SpanStyle::VeryUnsure => (
                plain,
                tint(HUD_TOKENS.err, 0.85),
                Some(UnderlineStyle {
                    thickness: px(2.0),
                    color: Some(Hsla::from(rgb(HUD_TOKENS.err))),
                    wavy: false,
                }),
            ),
        };
        text.push_str(&span.text);
        runs.push(run(span.text.len(), run_font, Hsla::from(color), underline));
    }
    text.push('▍');
    runs.push(run(
        '▍'.len_utf8(),
        font(ui_font()),
        Hsla::from(rgb(caret)),
        None,
    ));
    div()
        .text_size(px(BODY.size))
        .line_height(px(BODY.line))
        .child(StyledText::new(text).with_runs(runs))
}

fn run(len: usize, font: Font, color: Hsla, underline: Option<UnderlineStyle>) -> TextRun {
    TextRun {
        len,
        font,
        color,
        background_color: None,
        underline,
        strikethrough: None,
    }
}

/// The thin load or download bar along the bottom, inset 18 pt (spec A).
fn load_bar(progress: f32, colour: u32) -> Div {
    div()
        .absolute()
        .left(px(HUD_LOAD_INSET))
        .right(px(HUD_LOAD_INSET))
        .bottom(px(HUD_LOAD_BOTTOM))
        .h(px(HUD_BAR_H))
        .rounded_full()
        .bg(rgb(HUD_TOKENS.chip))
        .child(
            div()
                .h(px(HUD_BAR_H))
                .rounded_full()
                .bg(rgb(colour))
                .w(DefiniteLength::Fraction(progress.clamp(0.0, 1.0))),
        )
}

/// Render one state as the pill: orb, waveform, label, meta, score, fix
/// button; under the row the live text and the notes. `scroll` keeps the
/// newest words in view across states.
fn hud_island(state: &HudState, on_fix: Option<&FixCallback>, scroll: &TranscriptScroll) -> Div {
    let model = render_model(state);
    let listening = state.listening();
    let (row_h, orb_size) = if state.is_row() {
        (HUD_ROW_H, HUD_ORB)
    } else {
        (HUD_CHIP_H, HUD_CHIP_ORB)
    };
    let accent = accent_colour(model.accent);
    let text = listening.and_then(Listening::text);
    let notes = listening.map(Listening::notes).unwrap_or_default();
    let has_text = text.is_some() || !notes.is_empty();

    let mut row = div()
        .min_h(px(row_h))
        .flex()
        .items_center()
        .gap(px(10.0))
        .pl(px(HUD_PILL_PAD_L))
        .pr(px(HUD_PILL_PAD_R))
        .child(orb_view(model.orb, orb_size, accent));
    if state.is_row() {
        row = row.child(wave(wave_bars(listening), accent));
    }
    row = row.child(label(&model.title));
    if let Some(copy) = &model.meta {
        let countdown = listening.is_some_and(|l| l.countdown_ms.is_some());
        row = row.child(meta(copy, countdown));
    }
    if let Some(c) = state.confidence() {
        row = row.child(badge(c));
    }
    if let Some((copy, fix)) = model.fix {
        row = row.child(fix_button(copy, fix, on_fix));
    }

    let radius = if has_text {
        HUD_TEXT_RADIUS
    } else {
        row_h / 2.0
    };
    let mut pill_el = pill(
        radius,
        glow_colour(model.accent),
        scroll.text_w + (HUD_MAX_W - HUD_TEXT_MAX_W),
    )
    .child(row);

    if has_text {
        let mut area = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .max_w(px(scroll.text_w))
            .px(px(18.0))
            .pb(px(GRID * 3.0));
        if let (Some(text), Some(listening)) = (text, listening) {
            let spans = word_spans(
                text,
                &listening.word_confidence,
                listening.stable_len,
                LIVE_TAIL_CHARS,
            );
            // While words arrive the pill holds its full width, so it does
            // not grow word by word; the transcript scrolls once it fills
            // the area.
            area = area
                .w(px(scroll.text_w))
                .child(transcript(live_text(&spans, accent), scroll));
        }
        for note in notes {
            area = area.child(
                div()
                    .text_size(px(CAPTION.size))
                    .font_family(ui_font())
                    .text_color(rgb(HUD_TOKENS.soft))
                    .child(note),
            );
        }
        pill_el = pill_el.child(area);
    }
    if let Some(progress) = model.progress {
        // The bar keeps clear of the text above it.
        pill_el = pill_el
            .pb(px(HUD_LOAD_BOTTOM + 1.0))
            .child(load_bar(progress, accent));
    }
    pill_el
}

/// The scrolling transcript: wraps to the area's width (no sideways
/// scrolling), grows to [`HUD_TRANSCRIPT_MAX_H`], then scrolls vertically
/// with a thin thumb on the right showing where the view is.
fn transcript(text: Div, scroll: &TranscriptScroll) -> Div {
    let scroller = div()
        .id("hud-transcript")
        .w_full()
        .max_h(px(HUD_TRANSCRIPT_MAX_H))
        .overflow_y_scroll()
        .track_scroll(&scroll.handle)
        .pr(px(10.0))
        .child(text);
    let mut wrap = div().relative().w_full();
    if let Some((top, height)) = scroll_thumb(&scroll.handle) {
        wrap = wrap.child(
            div()
                .absolute()
                .right(px(0.0))
                .top(px(top))
                .w(px(SCROLL_THUMB_W))
                .h(px(height))
                .rounded_full()
                .bg(tint(HUD_TOKENS.soft, 0.55)),
        );
    }
    wrap.child(scroller)
}

/// Width of the transcript's scroll thumb.
const SCROLL_THUMB_W: f32 = 4.0;
/// The shortest the thumb gets, so it stays easy to see.
const SCROLL_THUMB_MIN_H: f32 = 18.0;

/// The thumb's (top, height) in px from the last layout, or `None` when the
/// transcript fits (nothing to scroll).
fn scroll_thumb(handle: &ScrollHandle) -> Option<(f32, f32)> {
    let viewport = f32::from(handle.bounds().size.height);
    let max = f32::from(handle.max_offset().y);
    thumb_geometry(viewport, max, -f32::from(handle.offset().y))
}

/// Thumb geometry for a `viewport` px tall view over `viewport + max` px of
/// content, scrolled `scrolled` px down: (top, height), or `None` when
/// nothing scrolls.
fn thumb_geometry(viewport: f32, max: f32, scrolled: f32) -> Option<(f32, f32)> {
    if viewport <= 0.0 || max <= 0.5 {
        return None;
    }
    let content = viewport + max;
    let height = (viewport * viewport / content)
        .max(SCROLL_THUMB_MIN_H)
        .min(viewport);
    let fraction = (scrolled / max).clamp(0.0, 1.0);
    Some((fraction * (viewport - height), height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_grows_with_the_transcript_column() {
        assert_eq!(
            HudLayout::default().window_size(),
            (HUD_WINDOW_W, HUD_WINDOW_H)
        );
        let wide = HudLayout {
            text_w: 756.0,
            anchor_bottom: true,
        };
        assert_eq!(wide.window_size(), (756.0 + 80.0, HUD_WINDOW_H));
    }

    #[test]
    fn the_input_region_follows_the_painted_pill_once_per_change() {
        let state = HudState::Decoding {
            finishing_load: false,
        };
        let mut view = HudView::new(state, None);
        // Not painted yet: the surface keeps its default region.
        assert_eq!(view.take_input_region_change(), None);
        let pill = Bounds::new(point(px(40.0), px(8.0)), gpui::size(px(240.0), px(52.0)));
        view.pill_bounds.set(Some(pill));
        assert_eq!(view.take_input_region_change(), Some(pill));
        // Same bounds: nothing to send again.
        assert_eq!(view.take_input_region_change(), None);
        let taller = Bounds::new(point(px(40.0), px(8.0)), gpui::size(px(600.0), px(140.0)));
        view.pill_bounds.set(Some(taller));
        assert_eq!(view.take_input_region_change(), Some(taller));
    }

    #[test]
    fn thumb_tracks_the_scroll_position() {
        assert_eq!(thumb_geometry(180.0, 0.0, 0.0), None);
        assert_eq!(thumb_geometry(0.0, 100.0, 0.0), None);
        // Content twice the viewport: half-height thumb, top to bottom.
        assert_eq!(thumb_geometry(180.0, 180.0, 0.0), Some((0.0, 90.0)));
        assert_eq!(thumb_geometry(180.0, 180.0, 180.0), Some((90.0, 90.0)));
        assert_eq!(thumb_geometry(180.0, 180.0, 90.0), Some((45.0, 90.0)));
        // Very long content: the thumb keeps its minimum height.
        let (top, height) = thumb_geometry(180.0, 100_000.0, 100_000.0).unwrap_or_default();
        assert_eq!(height, SCROLL_THUMB_MIN_H);
        assert!((top - (180.0 - SCROLL_THUMB_MIN_H)).abs() < 1e-3);
    }
}
