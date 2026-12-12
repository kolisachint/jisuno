//! The HUD state model: every HUD state from `app-ui.md` §3.3 plus the §7
//! error states that draw a HUD line, and the exact copy each one shows.
//!
//! Pure: no GPUI dependency, so Linux CI builds and tests this module.
//! The GPUI view (`hud_view`, macOS and Linux) renders [`HudModel`] and the
//! pill helpers below (orb, waveform, confidence badge, live-text spans).

use jisuno_logic::keybindings::{Command, Keybindings, Platform};

use crate::tokens::{format_countdown, CONFIDENCE_HIGH, CONFIDENCE_MEDIUM};

/// Dictate or command mode: always also a word, never colour alone (§1.1, §8).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Dictate,
    Command,
}

/// Every HUD state from `app-ui.md` §3.3 (H1..H18) and §7.
///
/// Listening states carry their modifiers (loading bar, partial text,
/// countdown, notes): the prototype draws them as extra lines under one
/// listening row, and one HUD state replaces the last (§3.2).
///
/// The `confidence`, `word_confidence` and `stable_len` fields feed the pill's
/// confidence badge and live-text spans (see [`word_spans`]). `None` or empty
/// means the model reported nothing for that value.
#[derive(Debug, Clone, PartialEq)]
pub enum HudState {
    /// H1: hold Right ⌥ past 150 ms, or ⌃⌥Space. `level` is 0..=1.
    ListeningDictate {
        level: f32,
        hands_free: bool,
        loading: Option<f32>,
        partial: Option<String>,
        countdown_ms: Option<u64>,
        bluetooth: bool,
        missing_device: Option<String>,
        /// Utterance confidence, 0..=1, when the model reports one.
        confidence: Option<f32>,
        /// Per-word confidence, aligned with the words of `partial`.
        word_confidence: Vec<f32>,
        /// Characters of `partial` that are confirmed (the rest may still change).
        stable_len: Option<usize>,
        /// Recent levels, oldest first, at most [`WAVE_BARS`] (newer past that
        /// are the ones kept). Empty means no history: the waveform falls back
        /// to `level`.
        level_history: Vec<f32>,
    },
    /// H2: hold Right ⌘ past 150 ms.
    ListeningCommand {
        level: f32,
        loading: Option<f32>,
        partial: Option<String>,
        confidence: Option<f32>,
        word_confidence: Vec<f32>,
        stable_len: Option<usize>,
        /// As on [`HudState::ListeningDictate`].
        level_history: Vec<f32>,
    },
    /// Hands-free session paused (copy: `Paused`). `elapsed_ms` is the time
    /// recorded so far; the pill shows it next to the label.
    Paused { mode: Mode, elapsed_ms: u64 },
    /// H6: key-up or hands-free end. `finishing_load` selects the meta copy.
    Decoding { mode: Mode, finishing_load: bool },
    /// H7: dictation inserted. `latency_ms` is `Some` only when
    /// `theme.json` `hud.show_latency` is on. `confidence` as above.
    Inserted {
        words: u32,
        latency_ms: Option<u64>,
        confidence: Option<f32>,
    },
    /// H8: a command's steps all succeeded.
    RanCommand { label: String },
    /// H9: Esc while listening or confirming.
    Cancelled,
    /// H10: a command with `confirm: true`. Waits for Return/Esc.
    Confirm { command: String, first_step: String },
    /// H10 timeout: 6 s with no answer.
    ConfirmExpired,
    /// H11: the matcher finds nothing close enough.
    NoMatch { suggestion: String },
    /// Runner `Resolution::NoMatch`: no eligible command, nothing runs.
    /// HUD copy: `No command matched`.
    NoCommandMatched,
    /// Runner `Resolution::Failed` after a match (slot fill failure).
    /// HUD copy: `Could not run "<label>": <reason>`.
    ResolveFailed { label: String, reason: String },
    /// H12: a step fails; earlier steps stay done.
    StepFailed {
        step: u32,
        total: u32,
        action: String,
        reason: String,
    },
    /// H13: a file fails validation on reload, or another notice. `location`
    /// names the place (`permissions`); empty when `message` is the whole copy,
    /// as for a config reload (`file:line: text · using last good config`).
    ConfigError { location: String, message: String },
    /// H14: the focused app quit or its window closed before key-up.
    FocusLost,
    /// H15: a hold or key while Secure Input is on.
    SecureInput { app: String },
    /// §7: no microphone opened. No level, no listening row.
    NoMicrophone,
    /// §7: microphone permission revoked.
    MicrophoneOff,
    /// §7: Accessibility revoked; the text goes to Recent.
    InsertBlocked,
    /// §7: the model is not downloaded. The mic does not open.
    ModelMissing,
    /// §7: a model download already runs. The mic does not open.
    ModelDownloading { percent: u32 },
    /// H18: a load finished with no hold running.
    ModelReady,
}

/// The HUD accent: fills, glyphs and chips. The HUD is always dark (§1.1),
/// so these are the `hud_*` tokens, not the palette accents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudAccent {
    Dictate,
    Command,
    Ok,
    Error,
    Neutral,
    Paused,
    Processing,
}

/// The HUD glyph: level bars while listening, a spinner while decoding.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HudIcon {
    Level(f32),
    Spinner,
    None,
}

/// What the HUD view draws: the mode/chip line.
///
/// `primary_text` is the mode label or chip copy; `secondary_text` is the
/// right-aligned meta (`esc to cancel`, the countdown, latency). `progress`
/// is 0..=1 for the thin load/download bars. The optional second line
/// (partial text, confirm body, notes) comes from [`detail_lines`].
#[derive(Debug, Clone, PartialEq)]
pub struct HudModel {
    pub accent: HudAccent,
    pub icon: HudIcon,
    pub primary_text: String,
    pub secondary_text: Option<String>,
    pub progress: Option<f32>,
    pub dismiss_after_ms: Option<u64>,
}

/// A control the HUD emits and the app performs. The view never acts itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudIntent {
    /// Pause a hands-free session.
    Pause,
    /// Resume a paused session.
    Resume,
    /// End the session and transcribe what was captured.
    Stop,
}

/// The intent of the HUD's pause/play button: pause while running, resume
/// while paused.
pub fn toggle_intent(state: &HudState) -> HudIntent {
    match state {
        HudState::Paused { .. } => HudIntent::Resume,
        _ => HudIntent::Pause,
    }
}

/// Key labels the HUD copy names, rendered for the running platform. The app
/// builds them from the user's keybindings, so a rebound key shows its new
/// label and a key with no binding drops its hint. Nothing here hard-codes a
/// chord.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyLabels {
    /// The `voice.pause` key, e.g. `⌃⌥P` on macOS or `Ctrl+Alt+P` on Linux.
    pub pause: Option<String>,
}

impl KeyLabels {
    /// Labels for `bindings` on `platform`. The first binding of
    /// `voice.pause` wins; none means no pause label.
    pub fn from_bindings(bindings: &Keybindings, platform: Platform) -> Self {
        let pause = bindings
            .bindings
            .iter()
            .find(|b| b.command == Command::Pause)
            .map(|b| b.key.display_on(platform));
        Self { pause }
    }
}

/// Map a state to its model: the exact copy strings from `app-ui.md` §3.3/§7.
/// `keys` supplies the key labels the copy names.
pub fn render_model(state: &HudState, keys: &KeyLabels) -> HudModel {
    match state {
        HudState::ListeningDictate {
            level,
            hands_free,
            loading,
            countdown_ms,
            ..
        } => {
            let meta = match countdown_ms {
                Some(left) => format_countdown(*left),
                None if *hands_free => "hands-free · esc to cancel".into(),
                None => "esc to cancel".into(),
            };
            HudModel {
                accent: HudAccent::Dictate,
                icon: HudIcon::Level(level.clamp(0.0, 1.0)),
                primary_text: "Listening…".into(),
                secondary_text: Some(meta),
                progress: *loading,
                dismiss_after_ms: None,
            }
        }
        HudState::ListeningCommand { level, loading, .. } => HudModel {
            accent: HudAccent::Command,
            icon: HudIcon::Level(level.clamp(0.0, 1.0)),
            primary_text: "Command".into(),
            secondary_text: Some("esc to cancel".into()),
            progress: *loading,
            dismiss_after_ms: None,
        },
        HudState::Paused { .. } => HudModel {
            accent: HudAccent::Paused,
            icon: HudIcon::None,
            primary_text: "Paused".into(),
            secondary_text: Some(match &keys.pause {
                Some(pause) => format!("{pause} to resume · esc to cancel"),
                None => "esc to cancel".into(),
            }),
            progress: None,
            dismiss_after_ms: None,
        },
        HudState::Decoding {
            mode,
            finishing_load,
        } => HudModel {
            accent: HudAccent::Processing,
            icon: HudIcon::Spinner,
            primary_text: match mode {
                Mode::Dictate => "Processing…".into(),
                Mode::Command => "Command".into(),
            },
            secondary_text: Some(if *finishing_load {
                "finishing model load".into()
            } else {
                "decoding".into()
            }),
            progress: None,
            dismiss_after_ms: None,
        },
        HudState::Inserted {
            words, latency_ms, ..
        } => HudModel {
            accent: HudAccent::Ok,
            icon: HudIcon::None,
            primary_text: format!(
                "Inserted {words} {}",
                if *words == 1 { "word" } else { "words" }
            ),
            secondary_text: latency_ms.map(|ms| format!("{ms} ms")),
            progress: None,
            dismiss_after_ms: Some(1200),
        },
        HudState::RanCommand { label } => HudModel {
            accent: HudAccent::Ok,
            icon: HudIcon::None,
            primary_text: format!("Ran \"{label}\""),
            secondary_text: None,
            progress: None,
            dismiss_after_ms: Some(1300),
        },
        HudState::Cancelled => HudModel {
            accent: HudAccent::Neutral,
            icon: HudIcon::None,
            primary_text: "Cancelled".into(),
            secondary_text: None,
            progress: None,
            dismiss_after_ms: Some(700),
        },
        HudState::Confirm { .. } => HudModel {
            accent: HudAccent::Command,
            icon: HudIcon::None,
            primary_text: "Command".into(),
            secondary_text: None,
            progress: None,
            dismiss_after_ms: None,
        },
        HudState::ConfirmExpired => HudModel {
            accent: HudAccent::Neutral,
            icon: HudIcon::None,
            primary_text: "Not run".into(),
            secondary_text: None,
            progress: None,
            dismiss_after_ms: Some(1000),
        },
        HudState::NoMatch { suggestion } => HudModel {
            accent: HudAccent::Neutral,
            icon: HudIcon::None,
            primary_text: format!("Did you mean \"{suggestion}\"?"),
            secondary_text: None,
            progress: None,
            dismiss_after_ms: Some(2500),
        },
        HudState::NoCommandMatched => HudModel {
            accent: HudAccent::Neutral,
            icon: HudIcon::None,
            primary_text: "No command matched".into(),
            secondary_text: None,
            progress: None,
            dismiss_after_ms: Some(2500),
        },
        HudState::ResolveFailed { label, reason } => HudModel {
            accent: HudAccent::Error,
            icon: HudIcon::None,
            primary_text: format!("Could not run \"{label}\": {reason}"),
            secondary_text: None,
            progress: None,
            dismiss_after_ms: Some(4000),
        },
        HudState::StepFailed {
            step,
            total,
            action,
            reason,
        } => HudModel {
            accent: HudAccent::Error,
            icon: HudIcon::None,
            primary_text: format!("Step {step} of {total} failed: {action} · {reason}"),
            secondary_text: None,
            progress: None,
            dismiss_after_ms: Some(4000),
        },
        HudState::ConfigError { location, message } => HudModel {
            accent: HudAccent::Error,
            icon: HudIcon::None,
            primary_text: config_error_copy(location, message),
            secondary_text: None,
            progress: None,
            dismiss_after_ms: Some(6000),
        },
        HudState::FocusLost => HudModel {
            accent: HudAccent::Error,
            icon: HudIcon::None,
            primary_text: "Focus lost: text in Recent".into(),
            secondary_text: None,
            progress: None,
            dismiss_after_ms: Some(4000),
        },
        HudState::SecureInput { app } => HudModel {
            accent: HudAccent::Error,
            icon: HudIcon::None,
            primary_text: format!("Secure input on ({app}) · keys paused"),
            secondary_text: None,
            progress: None,
            dismiss_after_ms: Some(3000),
        },
        HudState::NoMicrophone => HudModel {
            accent: HudAccent::Error,
            icon: HudIcon::None,
            primary_text: "No microphone found · dictation off".into(),
            secondary_text: None,
            progress: None,
            dismiss_after_ms: Some(4000),
        },
        HudState::MicrophoneOff => HudModel {
            accent: HudAccent::Error,
            icon: HudIcon::None,
            primary_text: "Microphone access is off · open System Settings".into(),
            secondary_text: None,
            progress: None,
            dismiss_after_ms: Some(4000),
        },
        HudState::InsertBlocked => HudModel {
            accent: HudAccent::Error,
            icon: HudIcon::None,
            primary_text: "Can't insert: Accessibility is off · text in Recent".into(),
            secondary_text: None,
            progress: None,
            dismiss_after_ms: Some(4000),
        },
        HudState::ModelMissing => HudModel {
            accent: HudAccent::Error,
            icon: HudIcon::None,
            primary_text: "Model not downloaded · open Settings → Model".into(),
            secondary_text: None,
            progress: None,
            dismiss_after_ms: Some(4000),
        },
        HudState::ModelDownloading { percent } => HudModel {
            accent: HudAccent::Neutral,
            icon: HudIcon::None,
            primary_text: format!("Model downloading · {percent}%"),
            secondary_text: None,
            progress: Some((*percent).clamp(0, 100) as f32 / 100.0),
            dismiss_after_ms: None,
        },
        HudState::ModelReady => HudModel {
            accent: HudAccent::Ok,
            icon: HudIcon::None,
            primary_text: "Model ready".into(),
            secondary_text: None,
            progress: None,
            dismiss_after_ms: Some(900),
        },
    }
}

/// H13 copy: `location: message`, or the message alone when there is no
/// location. The reload suffix lives in the message, written by the caller.
fn config_error_copy(location: &str, message: &str) -> String {
    if location.is_empty() {
        message.to_string()
    } else {
        format!("{location}: {message}")
    }
}

/// The optional second line of a state: the listening partial with the
/// caret (or `listening…` before the first word) plus the H16/H17 notes,
/// or the H10 confirm body. One string per drawn line (§3.3).
pub fn detail_lines(state: &HudState) -> Vec<String> {
    match state {
        HudState::ListeningDictate {
            partial,
            bluetooth,
            missing_device,
            ..
        } => {
            let mut lines = vec![match partial {
                Some(words) if !words.trim().is_empty() => format!("{words} ▍"),
                _ => "listening…".into(),
            }];
            if *bluetooth {
                lines.push("Bluetooth mic: lower quality, more latency".into());
            }
            if let Some(name) = missing_device {
                lines.push(format!("Mic \"{name}\" not found · using system input"));
            }
            lines
        }
        HudState::ListeningCommand { partial, .. } => vec![match partial {
            Some(words) if !words.trim().is_empty() => format!("{words} ▍"),
            _ => "listening…".into(),
        }],
        HudState::Confirm {
            command,
            first_step,
        } => vec![format!(
            "Run \"{command}\"? {first_step} · Return to run · Esc to cancel"
        )],
        _ => Vec::new(),
    }
}

/// Keep the tail of a long partial text: the HUD must show the newest words
/// (prototype `v3.html`: the row clips; the view truncates instead).
/// Returns the last `max_chars` characters on a char boundary.
pub fn tail_text(text: &str, max_chars: usize) -> &str {
    if max_chars == 0 {
        return "";
    }
    let count = text.chars().count();
    if count <= max_chars {
        return text;
    }
    let idx = text
        .char_indices()
        .nth(count - max_chars)
        .map(|(i, _)| i)
        .unwrap_or(0);
    &text[idx..]
}

/// How many characters of partial text the HUD keeps (§3.3 H4). The live
/// transcript scrolls, so this only bounds memory and layout cost for very
/// long hands-free sessions (about an hour of speech).
pub const PARTIAL_TAIL_CHARS: usize = 40_000;

/// How many characters the pill's live-text area draws: the whole kept
/// partial (the area scrolls, newest words at the bottom).
pub const LIVE_TAIL_CHARS: usize = PARTIAL_TAIL_CHARS;

/// Drop the confidence entries of the words that [`tail_text`] cut from the
/// front of `text`, so the scores stay aligned with the kept words.
/// `word_confidence` is aligned with the words of the full `text`.
pub fn tail_word_confidence(text: &str, tail: &str, word_confidence: &[f32]) -> Vec<f32> {
    let cut = text.len().saturating_sub(tail.len());
    if cut == 0 {
        return word_confidence.to_vec();
    }
    // Words that end inside the cut prefix are gone (a word split by the cut
    // keeps its score, since its tail is still shown).
    let dropped = word_ranges(text)
        .into_iter()
        .take_while(|&(_, end)| end <= cut)
        .count();
    word_confidence.iter().skip(dropped).copied().collect()
}

/// The partial text of a listening state, when it has any words.
pub fn partial_text(state: &HudState) -> Option<&str> {
    match state {
        HudState::ListeningDictate {
            partial: Some(text),
            ..
        }
        | HudState::ListeningCommand {
            partial: Some(text),
            ..
        } if !text.trim().is_empty() => Some(text.as_str()),
        _ => None,
    }
}

/// The confidence the pill badge shows: listening utterances and inserted
/// dictation. `None` hides the badge.
pub fn confidence(state: &HudState) -> Option<f32> {
    match state {
        HudState::ListeningDictate { confidence, .. }
        | HudState::ListeningCommand { confidence, .. }
        | HudState::Inserted { confidence, .. } => *confidence,
        _ => None,
    }
}

/// The confidence band: high from [`CONFIDENCE_HIGH`], medium from
/// [`CONFIDENCE_MEDIUM`], low below (§3.4). NaN is low.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Band {
    High,
    Medium,
    Low,
}

pub fn confidence_band(c: f32) -> Band {
    if c >= CONFIDENCE_HIGH {
        Band::High
    } else if c >= CONFIDENCE_MEDIUM {
        Band::Medium
    } else {
        Band::Low
    }
}

/// The badge text: the confidence as a whole percent, round half up, clamped
/// to 0..=100 (`0.98` gives `98%`).
pub fn badge_text(c: f32) -> String {
    let pct = (c.clamp(0.0, 1.0) * 100.0 + 0.5).floor() as u32;
    format!("{pct}%")
}

/// How one run of live text is drawn (§3.3 H4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpanStyle {
    /// Stable words: `hud.text`.
    Confirmed,
    /// The tail the model may still revise: `hud.soft`, italic.
    Provisional,
    /// Confidence below medium: err underline, err text at 85 %.
    LowConfidence,
}

/// A run of the live text with one style. Adjacent runs of one style merge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordSpan {
    pub text: String,
    pub style: SpanStyle,
}

/// Split the newest `max_chars` of `text` into styled runs.
///
/// `word_confidence` is aligned with the whitespace-separated words of the
/// full `text`; a missing entry means no score for that word. `stable_len` is
/// the number of leading characters that are confirmed: a word that ends past
/// it is provisional. Without `stable_len` only the last word is provisional
/// (the model gave no split). Low-confidence words win over provisional.
/// Whitespace between words takes the base (confirmed or provisional) style
/// of the word after it, so the runs read as one line and a low-confidence
/// underline never covers the space before the word. Trailing whitespace is
/// dropped.
pub fn word_spans(
    text: &str,
    word_confidence: &[f32],
    stable_len: Option<usize>,
    max_chars: usize,
) -> Vec<WordSpan> {
    let tail = tail_text(text, max_chars);
    let offset = text.len() - tail.len();
    let stable_end = stable_len.map(|n| {
        text.char_indices()
            .nth(n)
            .map(|(i, _)| i)
            .unwrap_or(text.len())
    });
    let words = word_ranges(text);
    let last = words.len().checked_sub(1);
    let mut out: Vec<WordSpan> = Vec::new();
    let mut cursor = offset;
    for (i, &(start, end)) in words.iter().enumerate() {
        if end <= offset {
            continue;
        }
        let provisional = match stable_end {
            Some(stable) => end > stable,
            None => Some(i) == last,
        };
        let base = if provisional {
            SpanStyle::Provisional
        } else {
            SpanStyle::Confirmed
        };
        // The gap before a word keeps the word's base style: the underline
        // covers the word only, never the leading space.
        let style = if word_confidence
            .get(i)
            .is_some_and(|&c| c < CONFIDENCE_MEDIUM)
        {
            SpanStyle::LowConfidence
        } else {
            base
        };
        let start = start.max(offset);
        push_span(&mut out, &text[cursor..start], base);
        push_span(&mut out, &text[start..end], style);
        cursor = end;
    }
    out
}

fn push_span(out: &mut Vec<WordSpan>, text: &str, style: SpanStyle) {
    if text.is_empty() {
        return;
    }
    if let Some(last) = out.last_mut() {
        if last.style == style {
            last.text.push_str(text);
            return;
        }
    }
    out.push(WordSpan {
        text: text.to_string(),
        style,
    });
}

/// Byte ranges of the whitespace-separated words in `text`.
fn word_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in text.char_indices() {
        match (c.is_whitespace(), start) {
            (false, None) => start = Some(i),
            (true, Some(s)) => {
                out.push((s, i));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(s) = start {
        out.push((s, text.len()));
    }
    out
}

/// The waveform: 13 bars, 3 pt wide (§3), heights 4..=26 pt from the level.
pub const WAVE_BARS: usize = 13;
pub const WAVE_MIN_H: f32 = 4.0;
pub const WAVE_MAX_H: f32 = 26.0;

/// Fixed per-bar profile so the bars do not read as one flat block; the
/// level scales it. The HUD has only the current level (no history yet).
const WAVE_SHAPE: [f32; WAVE_BARS] = [
    0.45, 0.62, 0.80, 0.95, 0.70, 0.88, 1.00, 0.82, 0.92, 0.66, 0.84, 0.60, 0.40,
];

/// Height in pt of bar `index` at `level` (clamped to 0..=1).
pub fn wave_height(level: f32, index: usize) -> f32 {
    let shape = WAVE_SHAPE.get(index).copied().unwrap_or(0.0);
    WAVE_MIN_H + (WAVE_MAX_H - WAVE_MIN_H) * level.clamp(0.0, 1.0) * shape
}

/// Opacity of bar `index`: the outer bars fade from 0.45 to 1 at the centre.
pub fn wave_alpha(index: usize) -> f32 {
    let centre = (WAVE_BARS - 1) as f32 / 2.0;
    let distance = (index as f32 - centre).abs() / centre;
    0.45 + 0.55 * (1.0 - distance.min(1.0))
}

/// Bar height in pt for a level (clamped to 0..=1), without the fixed shape.
/// Used for real level history, where each bar is one measured level.
pub fn level_height(level: f32) -> f32 {
    WAVE_MIN_H + (WAVE_MAX_H - WAVE_MIN_H) * level.clamp(0.0, 1.0)
}

/// The level history a listening state carries, when it has any.
pub fn wave_history(state: &HudState) -> Option<&[f32]> {
    match state {
        HudState::ListeningDictate { level_history, .. }
        | HudState::ListeningCommand { level_history, .. }
            if !level_history.is_empty() =>
        {
            Some(level_history.as_slice())
        }
        _ => None,
    }
}

/// Heights in pt of the 13 bars for a level history, left to right with the
/// newest level on the right. Missing older bars sit at the minimum height.
/// Only the newest [`WAVE_BARS`] levels are used.
pub fn history_bar_heights(history: &[f32]) -> [f32; WAVE_BARS] {
    let mut heights = [WAVE_MIN_H; WAVE_BARS];
    let kept = &history[history.len().saturating_sub(WAVE_BARS)..];
    let offset = WAVE_BARS - kept.len();
    for (slot, &level) in heights[offset..].iter_mut().zip(kept) {
        *slot = level_height(level);
    }
    heights
}

/// The level the waveform draws: listening states only. Decoding and paused
/// draw the flat dotted line instead (`None`).
pub fn wave_level(state: &HudState) -> Option<f32> {
    match state {
        HudState::ListeningDictate { level, .. } | HudState::ListeningCommand { level, .. } => {
            Some(level.clamp(0.0, 1.0))
        }
        _ => None,
    }
}

/// The state orb (§3): listening, paused, processing, result, error or
/// cancelled, each with its own glyph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudOrb {
    /// Listening dictate: gradient fill, white mic glyph.
    Mic,
    /// Command listening and confirm: gradient fill, `⌘` glyph.
    Command,
    /// Paused: paused ring, pause bars.
    Paused,
    /// Decoding: processing ring with a brighter arc.
    Processing,
    /// Inserted, ran, model ready: filled ok circle with a check.
    Done,
    /// Failures: err ring with `!`.
    Error,
    /// Cancelled, not run: err ring with `×`.
    Cancel,
    /// Notices (no match): neutral ring with `i`.
    Info,
    /// Model download: progress ring.
    Download,
}

pub fn orb(state: &HudState) -> HudOrb {
    match state {
        HudState::ListeningDictate { .. } => HudOrb::Mic,
        HudState::ListeningCommand { .. } | HudState::Confirm { .. } => HudOrb::Command,
        HudState::Paused { .. } => HudOrb::Paused,
        HudState::Decoding { .. } => HudOrb::Processing,
        HudState::Inserted { .. } | HudState::RanCommand { .. } | HudState::ModelReady => {
            HudOrb::Done
        }
        HudState::Cancelled | HudState::ConfirmExpired => HudOrb::Cancel,
        HudState::NoMatch { .. } | HudState::NoCommandMatched => HudOrb::Info,
        HudState::ModelDownloading { .. } => HudOrb::Download,
        HudState::ResolveFailed { .. }
        | HudState::StepFailed { .. }
        | HudState::ConfigError { .. }
        | HudState::FocusLost
        | HudState::SecureInput { .. }
        | HudState::NoMicrophone
        | HudState::MicrophoneOff
        | HudState::InsertBlocked
        | HudState::ModelMissing => HudOrb::Error,
    }
}

/// The row form (52 pt, with the waveform or the controls) versus the chip
/// form (44 pt, one line of copy): listening, paused, processing and the
/// confirm prompt are rows.
pub fn is_row(state: &HudState) -> bool {
    matches!(
        state,
        HudState::ListeningDictate { .. }
            | HudState::ListeningCommand { .. }
            | HudState::Paused { .. }
            | HudState::Decoding { .. }
            | HudState::Confirm { .. }
    )
}

/// Hands-free sessions (and paused ones) show the pause and stop buttons;
/// hold sessions have none, the key is the control (§3).
pub fn shows_controls(state: &HudState) -> bool {
    match state {
        HudState::ListeningDictate { hands_free, .. } => *hands_free,
        HudState::Paused { .. } => true,
        _ => false,
    }
}

/// `0:42`: the paused time, minutes and seconds (rounds down).
pub fn format_elapsed(ms: u64) -> String {
    let secs = ms / 1000;
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// One sample of every state, in spec order, for the gallery and eyeballing.
/// A long dictation for the scrolling-transcript sample: more words than
/// the transcript area shows, so it scrolls with the newest words at the
/// bottom.
pub const LONG_TRANSCRIPT_SAMPLE: &str = "Okay, notes from the planning call. \
We agreed to ship the settings window changes first, then the transcription \
popup, and then the model reliability work. The popup has to cope with long \
sessions, so it keeps the whole transcript and scrolls instead of cutting it \
to the last line. Sam asked whether the scroll position should follow the \
newest words; yes, unless I scroll back to read something, and then it stays \
put until I scroll down again. Next, the menu bar item: it must stay visible \
and open its panel on the first click every time. For the model, a stuck load \
should never leave the app waiting; if the streaming model fails we fall back \
to Parakeet and say so in the HUD. Action items: Priya owns the release notes, \
I will write the test plan, and we meet again on Thursday to review the build \
on a real Mac with real audio before anything goes out. One more thing before \
we wrap: the settings window should open at its usual size but stretch when \
dragged, and zoom in and out for anyone who finds the text small. That covers \
everything on the list for this week.";

pub fn all_samples() -> Vec<(&'static str, HudState)> {
    vec![
        (
            "H1 listening dictate",
            HudState::ListeningDictate {
                level: 0.7,
                hands_free: false,
                loading: None,
                partial: None,
                countdown_ms: None,
                bluetooth: false,
                missing_device: None,
                confidence: None,
                word_confidence: Vec::new(),
                stable_len: None,
                level_history: Vec::new(),
            },
        ),
        (
            "H1 hands-free",
            HudState::ListeningDictate {
                level: 0.5,
                hands_free: true,
                loading: None,
                partial: None,
                countdown_ms: None,
                bluetooth: false,
                missing_device: None,
                confidence: None,
                word_confidence: Vec::new(),
                stable_len: None,
                level_history: Vec::new(),
            },
        ),
        (
            "H1 listening 98 percent",
            HudState::ListeningDictate {
                level: 0.7,
                hands_free: true,
                loading: None,
                partial: None,
                countdown_ms: None,
                bluetooth: false,
                missing_device: None,
                confidence: Some(0.98),
                word_confidence: Vec::new(),
                stable_len: None,
                level_history: Vec::new(),
            },
        ),
        (
            "H1 listening 80 percent",
            HudState::ListeningDictate {
                level: 0.6,
                hands_free: false,
                loading: None,
                partial: None,
                countdown_ms: None,
                bluetooth: false,
                missing_device: None,
                confidence: Some(0.8),
                word_confidence: Vec::new(),
                stable_len: None,
                level_history: Vec::new(),
            },
        ),
        (
            "H1 listening 55 percent",
            HudState::ListeningDictate {
                level: 0.6,
                hands_free: false,
                loading: None,
                partial: None,
                countdown_ms: None,
                bluetooth: false,
                missing_device: None,
                confidence: Some(0.55),
                word_confidence: Vec::new(),
                stable_len: None,
                level_history: Vec::new(),
            },
        ),
        (
            "paused",
            HudState::Paused {
                mode: Mode::Dictate,
                elapsed_ms: 42_000,
            },
        ),
        (
            "H1 listening level history",
            HudState::ListeningDictate {
                level: 0.6,
                hands_free: false,
                loading: None,
                partial: None,
                countdown_ms: None,
                bluetooth: false,
                missing_device: None,
                confidence: None,
                word_confidence: Vec::new(),
                stable_len: None,
                level_history: vec![
                    0.1, 0.3, 0.2, 0.5, 0.8, 0.6, 0.9, 0.7, 0.4, 0.6, 0.3, 0.5, 0.6,
                ],
            },
        ),
        (
            "H2 listening command",
            HudState::ListeningCommand {
                level: 0.6,
                loading: None,
                partial: None,
                confidence: None,
                word_confidence: Vec::new(),
                stable_len: None,
                level_history: Vec::new(),
            },
        ),
        (
            "H3 model loads under speech",
            HudState::ListeningDictate {
                level: 0.4,
                hands_free: false,
                loading: Some(0.4),
                partial: None,
                countdown_ms: None,
                bluetooth: false,
                missing_device: None,
                confidence: None,
                word_confidence: Vec::new(),
                stable_len: None,
                level_history: Vec::new(),
            },
        ),
        (
            "H4 live partial text",
            HudState::ListeningDictate {
                level: 0.8,
                hands_free: false,
                loading: None,
                partial: Some("the quick brown fox jumps over the lazy dog".into()),
                countdown_ms: None,
                bluetooth: false,
                missing_device: None,
                confidence: Some(0.97),
                word_confidence: Vec::new(),
                stable_len: Some(20),
                level_history: Vec::new(),
            },
        ),
        (
            "H4 live partial low-confidence word",
            HudState::ListeningDictate {
                level: 0.8,
                hands_free: true,
                loading: None,
                partial: Some("the quick brown fox jumps over the lazy dog".into()),
                countdown_ms: None,
                bluetooth: false,
                missing_device: None,
                confidence: Some(0.86),
                word_confidence: vec![0.97, 0.95, 0.52, 0.96, 0.94, 0.93, 0.97, 0.9, 0.95],
                stable_len: Some(20),
                level_history: Vec::new(),
            },
        ),
        (
            "H4 live partial two lines",
            HudState::ListeningDictate {
                level: 0.9,
                hands_free: false,
                loading: None,
                partial: Some(
                    "the design stays out of your way and lets you flow naturally, \
                     so every sentence you speak lands where you expect it to land"
                        .into(),
                ),
                countdown_ms: None,
                bluetooth: false,
                missing_device: None,
                confidence: Some(0.93),
                word_confidence: Vec::new(),
                stable_len: Some(120),
                level_history: Vec::new(),
            },
        ),
        (
            "H5 countdown",
            HudState::ListeningDictate {
                level: 0.5,
                hands_free: false,
                loading: None,
                partial: Some("still talking after almost two minutes".into()),
                countdown_ms: Some(15_000),
                bluetooth: false,
                missing_device: None,
                confidence: None,
                word_confidence: Vec::new(),
                stable_len: None,
                level_history: Vec::new(),
            },
        ),
        (
            "H6 decoding",
            HudState::Decoding {
                mode: Mode::Dictate,
                finishing_load: false,
            },
        ),
        (
            "H6 decoding while loading",
            HudState::Decoding {
                mode: Mode::Dictate,
                finishing_load: true,
            },
        ),
        (
            "H7 inserted",
            HudState::Inserted {
                words: 9,
                latency_ms: None,
                confidence: None,
            },
        ),
        (
            "H7 inserted with latency",
            HudState::Inserted {
                words: 9,
                latency_ms: Some(142),
                confidence: None,
            },
        ),
        (
            "H7 inserted 98 percent",
            HudState::Inserted {
                words: 9,
                latency_ms: None,
                confidence: Some(0.98),
            },
        ),
        (
            "H8 ran command",
            HudState::RanCommand {
                label: "start working".into(),
            },
        ),
        ("H9 cancelled", HudState::Cancelled),
        (
            "H10 confirm prompt",
            HudState::Confirm {
                command: "clean build".into(),
                first_step: "cargo clean".into(),
            },
        ),
        ("H10 confirm timeout", HudState::ConfirmExpired),
        (
            "H11 no match",
            HudState::NoMatch {
                suggestion: "start working".into(),
            },
        ),
        ("H11 no command", HudState::NoCommandMatched),
        (
            "resolve failed",
            HudState::ResolveFailed {
                label: "open note".into(),
                reason: "missing slot value".into(),
            },
        ),
        (
            "H12 step failure",
            HudState::StepFailed {
                step: 2,
                total: 3,
                action: "window.tile".into(),
                reason: "no window \"terminal\"".into(),
            },
        ),
        (
            "H13 config error",
            HudState::ConfigError {
                location: String::new(),
                message: "keybindings.json:12: unknown key \"hald\" · using last good config"
                    .into(),
            },
        ),
        ("H14 focus lost", HudState::FocusLost),
        (
            "H15 secure input",
            HudState::SecureInput {
                app: "Terminal".into(),
            },
        ),
        (
            "H16 bluetooth mic",
            HudState::ListeningDictate {
                level: 0.5,
                hands_free: false,
                loading: None,
                partial: Some("dictating over bluetooth".into()),
                countdown_ms: None,
                bluetooth: true,
                missing_device: None,
                confidence: None,
                word_confidence: Vec::new(),
                stable_len: None,
                level_history: Vec::new(),
            },
        ),
        (
            "H17 missing device",
            HudState::ListeningDictate {
                level: 0.5,
                hands_free: false,
                loading: None,
                partial: None,
                countdown_ms: None,
                bluetooth: false,
                missing_device: Some("Scarlett 2i2".into()),
                confidence: None,
                word_confidence: Vec::new(),
                stable_len: None,
                level_history: Vec::new(),
            },
        ),
        ("H18 model ready", HudState::ModelReady),
        ("no microphone", HudState::NoMicrophone),
        ("microphone off", HudState::MicrophoneOff),
        ("accessibility off", HudState::InsertBlocked),
        ("model missing", HudState::ModelMissing),
        (
            "model downloading",
            HudState::ModelDownloading { percent: 42 },
        ),
        (
            "H4 long hands-free transcript",
            HudState::ListeningDictate {
                level: 0.5,
                hands_free: true,
                loading: None,
                partial: Some(LONG_TRANSCRIPT_SAMPLE.to_string()),
                countdown_ms: None,
                bluetooth: false,
                missing_device: None,
                confidence: None,
                word_confidence: Vec::new(),
                stable_len: None,
                level_history: Vec::new(),
            },
        ),
        (
            "H4 short partial",
            HudState::ListeningDictate {
                level: 0.6,
                hands_free: false,
                loading: None,
                partial: Some("Remind me to send the deck".to_string()),
                countdown_ms: None,
                bluetooth: false,
                missing_device: None,
                confidence: None,
                word_confidence: Vec::new(),
                stable_len: None,
                level_history: Vec::new(),
            },
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(state: &HudState) -> HudModel {
        render_model(state, &KeyLabels::default())
    }

    fn model_with(state: &HudState, keys: &KeyLabels) -> HudModel {
        render_model(state, keys)
    }

    fn dictate(partial: Option<&str>) -> HudState {
        HudState::ListeningDictate {
            level: 0.7,
            hands_free: false,
            loading: None,
            partial: partial.map(str::to_string),
            countdown_ms: None,
            bluetooth: false,
            missing_device: None,
            confidence: None,
            word_confidence: Vec::new(),
            stable_len: None,
            level_history: Vec::new(),
        }
    }

    #[test]
    fn listening_dictate_copy_and_meta() {
        let m = model(&dictate(None));
        assert_eq!(m.accent, HudAccent::Dictate);
        assert_eq!(m.icon, HudIcon::Level(0.7));
        assert_eq!(m.primary_text, "Listening…");
        assert_eq!(m.secondary_text.as_deref(), Some("esc to cancel"));
        assert_eq!(detail_lines(&dictate(None)), vec!["listening…"]);
        assert_eq!((m.progress, m.dismiss_after_ms), (None, None));
    }

    #[test]
    fn hands_free_and_countdown_meta() {
        let hf = HudState::ListeningDictate {
            level: 0.5,
            hands_free: true,
            loading: None,
            partial: None,
            countdown_ms: None,
            bluetooth: false,
            missing_device: None,
            confidence: None,
            word_confidence: Vec::new(),
            stable_len: None,
            level_history: Vec::new(),
        };
        assert_eq!(
            model(&hf).secondary_text.as_deref(),
            Some("hands-free · esc to cancel")
        );
        let cd = HudState::ListeningDictate {
            level: 0.5,
            hands_free: false,
            loading: None,
            partial: Some("words".into()),
            countdown_ms: Some(15_000),
            bluetooth: false,
            missing_device: None,
            confidence: None,
            word_confidence: Vec::new(),
            stable_len: None,
            level_history: Vec::new(),
        };
        let m = model(&cd);
        assert_eq!(m.secondary_text.as_deref(), Some("0:15 left"));
        assert_eq!(detail_lines(&cd), vec!["words ▍"]);
    }

    #[test]
    fn listening_command_copy() {
        let m = model(&HudState::ListeningCommand {
            level: 1.5,
            loading: Some(0.4),
            partial: None,
            confidence: None,
            word_confidence: Vec::new(),
            stable_len: None,
            level_history: Vec::new(),
        });
        assert_eq!(m.accent, HudAccent::Command);
        assert_eq!(m.icon, HudIcon::Level(1.0));
        assert_eq!(m.primary_text, "Command");
        assert_eq!(m.progress, Some(0.4));
    }

    #[test]
    fn paused_copy_and_meta() {
        let state = HudState::Paused {
            mode: Mode::Dictate,
            elapsed_ms: 42_000,
        };
        let m = model(&state);
        assert_eq!(m.accent, HudAccent::Paused);
        assert_eq!(m.icon, HudIcon::None);
        assert_eq!(m.primary_text, "Paused");
        let keys = KeyLabels {
            pause: Some("⌃⌥P".into()),
        };
        assert_eq!(
            model_with(&state, &keys).secondary_text.as_deref(),
            Some("⌃⌥P to resume · esc to cancel")
        );
        assert_eq!((m.progress, m.dismiss_after_ms), (None, None));
        assert!(detail_lines(&state).is_empty());
        assert!(shows_controls(&state));
        assert_eq!(orb(&state), HudOrb::Paused);
        assert!(is_row(&state));
    }

    #[test]
    fn format_elapsed_rounds_down() {
        assert_eq!(format_elapsed(0), "0:00");
        assert_eq!(format_elapsed(42_000), "0:42");
        assert_eq!(format_elapsed(61_999), "1:01");
        assert_eq!(format_elapsed(605_000), "10:05");
    }

    #[test]
    fn listening_notes_append_under_the_partial() {
        let state = HudState::ListeningDictate {
            level: 0.5,
            hands_free: false,
            loading: None,
            partial: Some("hi".into()),
            countdown_ms: None,
            bluetooth: true,
            missing_device: Some("Scarlett 2i2".into()),
            confidence: None,
            word_confidence: Vec::new(),
            stable_len: None,
            level_history: Vec::new(),
        };
        assert_eq!(
            detail_lines(&state),
            vec![
                "hi ▍",
                "Bluetooth mic: lower quality, more latency",
                "Mic \"Scarlett 2i2\" not found · using system input",
            ]
        );
        assert_eq!(detail_lines(&HudState::Cancelled), Vec::<String>::new());
    }

    #[test]
    fn decoding_copy() {
        let m = model(&HudState::Decoding {
            mode: Mode::Dictate,
            finishing_load: false,
        });
        assert_eq!(m.icon, HudIcon::Spinner);
        assert_eq!(m.accent, HudAccent::Processing);
        assert_eq!(m.primary_text, "Processing…");
        assert_eq!(m.secondary_text.as_deref(), Some("decoding"));
        let m = model(&HudState::Decoding {
            mode: Mode::Command,
            finishing_load: true,
        });
        assert_eq!(m.primary_text, "Command");
        assert_eq!(m.secondary_text.as_deref(), Some("finishing model load"));
    }

    #[test]
    fn inserted_copy_and_latency() {
        let m = model(&HudState::Inserted {
            words: 9,
            latency_ms: None,
            confidence: None,
        });
        assert_eq!(m.primary_text, "Inserted 9 words");
        assert_eq!(m.secondary_text, None);
        assert_eq!(m.dismiss_after_ms, Some(1200));
        let m = model(&HudState::Inserted {
            words: 1,
            latency_ms: Some(142),
            confidence: None,
        });
        assert_eq!(m.primary_text, "Inserted 1 word");
        assert_eq!(m.secondary_text.as_deref(), Some("142 ms"));
    }

    #[test]
    fn ran_cancelled_confirm_copies() {
        assert_eq!(
            model(&HudState::RanCommand {
                label: "start working".into()
            })
            .primary_text,
            "Ran \"start working\""
        );
        assert_eq!(
            model(&HudState::RanCommand { label: "x".into() }).dismiss_after_ms,
            Some(1300)
        );
        assert_eq!(model(&HudState::Cancelled).primary_text, "Cancelled");
        assert_eq!(model(&HudState::Cancelled).dismiss_after_ms, Some(700));
        let m = model(&HudState::Confirm {
            command: "clean build".into(),
            first_step: "cargo clean".into(),
        });
        assert_eq!(m.primary_text, "Command");
        assert_eq!(
            detail_lines(&HudState::Confirm {
                command: "clean build".into(),
                first_step: "cargo clean".into(),
            }),
            vec!["Run \"clean build\"? cargo clean · Return to run · Esc to cancel"]
        );
        assert_eq!(model(&HudState::ConfirmExpired).primary_text, "Not run");
        assert_eq!(
            model(&HudState::ConfirmExpired).dismiss_after_ms,
            Some(1000)
        );
    }

    #[test]
    fn runner_no_match_and_failed_copies() {
        let m = model(&HudState::NoCommandMatched);
        assert_eq!(m.primary_text, "No command matched");
        assert_eq!(m.dismiss_after_ms, Some(2500));
        assert!(detail_lines(&HudState::NoCommandMatched).is_empty());
        let failed = HudState::ResolveFailed {
            label: "open note".into(),
            reason: "missing slot value".into(),
        };
        let m = model(&failed);
        assert_eq!(
            m.primary_text,
            "Could not run \"open note\": missing slot value"
        );
        assert_eq!(m.dismiss_after_ms, Some(4000));
        assert!(detail_lines(&failed).is_empty());
    }

    #[test]
    fn no_match_step_failure_copies() {
        let m = model(&HudState::NoMatch {
            suggestion: "start working".into(),
        });
        assert_eq!(m.primary_text, "Did you mean \"start working\"?");
        assert_eq!(m.dismiss_after_ms, Some(2500));
        let m = model(&HudState::StepFailed {
            step: 2,
            total: 3,
            action: "window.tile".into(),
            reason: "no window \"terminal\"".into(),
        });
        assert_eq!(m.accent, HudAccent::Error);
        assert_eq!(
            m.primary_text,
            "Step 2 of 3 failed: window.tile · no window \"terminal\""
        );
        assert_eq!(m.dismiss_after_ms, Some(4000));
    }

    /// The copy is `location: message`, or the message alone without a
    /// location. Reload notices carry `· using last good config` in the message.
    #[test]
    fn config_error_copy_is_location_and_message() {
        let copy = |location: &str, message: &str| {
            model(&HudState::ConfigError {
                location: location.into(),
                message: message.into(),
            })
            .primary_text
        };
        assert_eq!(
            copy("", "settings.json:3: unknown key · using last good config"),
            "settings.json:3: unknown key · using last good config"
        );
        assert_eq!(
            copy(
                "permissions",
                "Hotkeys are not set up · run jisuno setup hyprland"
            ),
            "permissions: Hotkeys are not set up · run jisuno setup hyprland"
        );
        assert_eq!(
            copy("Keys paused", "Input Monitoring is off"),
            "Keys paused: Input Monitoring is off"
        );
        assert_eq!(
            copy(
                "asr-worker",
                "speech helper exited (signal 11) · restarts on next hold"
            ),
            "asr-worker: speech helper exited (signal 11) · restarts on next hold"
        );
    }

    #[test]
    fn config_focus_secure_copies() {
        let m = model(&HudState::ConfigError {
            location: String::new(),
            message: "keybindings.json:12: unknown key \"hald\" · using last good config".into(),
        });
        assert_eq!(
            m.primary_text,
            "keybindings.json:12: unknown key \"hald\" · using last good config"
        );
        assert_eq!(m.dismiss_after_ms, Some(6000));
        assert_eq!(
            model(&HudState::FocusLost).primary_text,
            "Focus lost: text in Recent"
        );
        assert_eq!(
            model(&HudState::SecureInput {
                app: "Terminal".into()
            })
            .primary_text,
            "Secure input on (Terminal) · keys paused"
        );
        assert_eq!(
            model(&HudState::SecureInput { app: "x".into() }).dismiss_after_ms,
            Some(3000)
        );
    }

    #[test]
    fn error_states_copy_and_dismiss() {
        for (state, copy, dismiss) in [
            (
                HudState::NoMicrophone,
                "No microphone found · dictation off",
                Some(4000),
            ),
            (
                HudState::MicrophoneOff,
                "Microphone access is off · open System Settings",
                Some(4000),
            ),
            (
                HudState::InsertBlocked,
                "Can't insert: Accessibility is off · text in Recent",
                Some(4000),
            ),
            (
                HudState::ModelMissing,
                "Model not downloaded · open Settings → Model",
                Some(4000),
            ),
            (HudState::ModelReady, "Model ready", Some(900)),
        ] {
            let m = model(&state);
            assert_eq!(m.primary_text, copy);
            assert_eq!(m.dismiss_after_ms, dismiss, "{copy}");
        }
        let m = model(&HudState::ModelDownloading { percent: 42 });
        assert_eq!(m.primary_text, "Model downloading · 42%");
        assert_eq!(m.progress, Some(0.42));
        assert_eq!(m.dismiss_after_ms, None);
    }

    #[test]
    fn tail_word_confidence_drops_cut_words() {
        let text = "one two three four";
        let tail = tail_text(text, 9); // "hree four"
        assert_eq!(
            tail_word_confidence(text, tail, &[0.1, 0.2, 0.3, 0.4]),
            vec![0.3, 0.4]
        );
        assert_eq!(
            tail_word_confidence(text, text, &[0.1, 0.2]),
            vec![0.1, 0.2]
        );
        let tail = tail_text(text, 4); // "four"
        assert_eq!(
            tail_word_confidence(text, tail, &[0.1, 0.2, 0.3]),
            Vec::<f32>::new()
        );
    }

    #[test]
    fn tail_text_keeps_the_tail() {
        assert_eq!(tail_text("hello", 90), "hello");
        assert_eq!(tail_text("hello world", 5), "world");
        assert_eq!(tail_text("héllo wörld", 5), "wörld");
        assert_eq!(tail_text("", 5), "");
        assert_eq!(tail_text("abc", 0), "");
    }

    #[test]
    fn confidence_band_uses_the_token_thresholds() {
        assert_eq!(confidence_band(0.98), Band::High);
        assert_eq!(confidence_band(CONFIDENCE_HIGH), Band::High);
        assert_eq!(confidence_band(0.89), Band::Medium);
        assert_eq!(confidence_band(CONFIDENCE_MEDIUM), Band::Medium);
        assert_eq!(confidence_band(0.69), Band::Low);
        assert_eq!(confidence_band(f32::NAN), Band::Low);
    }

    #[test]
    fn badge_text_rounds_half_up_and_clamps() {
        assert_eq!(badge_text(0.98), "98%");
        assert_eq!(badge_text(0.875), "88%");
        assert_eq!(badge_text(0.5), "50%");
        assert_eq!(badge_text(0.984), "98%");
        assert_eq!(badge_text(0.995), "100%");
        assert_eq!(badge_text(1.2), "100%");
        assert_eq!(badge_text(-0.3), "0%");
    }

    #[test]
    fn word_spans_split_provisional_tail() {
        // stable_len 10 confirms "the quick "; "brown" ends past it.
        let spans = word_spans("the quick brown fox", &[], Some(10), 90);
        assert_eq!(
            spans,
            vec![
                WordSpan {
                    text: "the quick".into(),
                    style: SpanStyle::Confirmed,
                },
                WordSpan {
                    text: " brown fox".into(),
                    style: SpanStyle::Provisional,
                },
            ]
        );
    }

    #[test]
    fn word_spans_without_stable_len_mark_the_last_word() {
        let spans = word_spans("hello big world", &[], None, 90);
        assert_eq!(
            spans,
            vec![
                WordSpan {
                    text: "hello big".into(),
                    style: SpanStyle::Confirmed,
                },
                WordSpan {
                    text: " world".into(),
                    style: SpanStyle::Provisional,
                },
            ]
        );
    }

    #[test]
    fn word_spans_low_confidence_wins_and_splits_runs() {
        let spans = word_spans("hello big world", &[0.95, 0.5, 0.95], None, 90);
        let styles: Vec<_> = spans.iter().map(|s| (s.text.as_str(), s.style)).collect();
        assert_eq!(
            styles,
            vec![
                ("hello ", SpanStyle::Confirmed),
                ("big", SpanStyle::LowConfidence),
                (" world", SpanStyle::Provisional),
            ]
        );
    }

    #[test]
    fn low_confidence_underline_skips_the_leading_space() {
        let spans = word_spans("alpha beta", &[0.2, 0.2], Some(5), 90);
        let low: Vec<&str> = spans
            .iter()
            .filter(|s| s.style == SpanStyle::LowConfidence)
            .map(|s| s.text.as_str())
            .collect();
        assert_eq!(low, vec!["alpha", "beta"]);
    }

    #[test]
    fn paused_hint_uses_the_passed_label() {
        let state = HudState::Paused {
            mode: Mode::Dictate,
            elapsed_ms: 0,
        };
        let linux =
            KeyLabels::from_bindings(&jisuno_logic::keybindings::defaults(), Platform::Linux);
        assert_eq!(
            model_with(&state, &linux).secondary_text.as_deref(),
            Some("Ctrl+Alt+P to resume · esc to cancel")
        );
        // An unbound pause drops the key from the copy.
        assert_eq!(
            model_with(&state, &KeyLabels::default())
                .secondary_text
                .as_deref(),
            Some("esc to cancel")
        );
    }

    #[test]
    fn key_labels_follow_the_user_binding() {
        let text = r#"{"bindings": [{"key": "ctrl+option+shift+p", "command": "voice.pause"}]}"#;
        let bindings = jisuno_logic::keybindings::parse(text).expect("valid");
        assert_eq!(
            KeyLabels::from_bindings(&bindings, Platform::MacOs)
                .pause
                .as_deref(),
            Some("⌃⌥⇧P")
        );
        assert_eq!(
            KeyLabels::from_bindings(&bindings, Platform::Linux)
                .pause
                .as_deref(),
            Some("Ctrl+Alt+Shift+P")
        );
        let none = jisuno_logic::keybindings::parse(r#"{"bindings": []}"#).expect("valid");
        assert_eq!(
            KeyLabels::from_bindings(&none, Platform::Linux),
            KeyLabels::default()
        );
    }

    #[test]
    fn toggle_intent_pauses_or_resumes() {
        let running = dictate(None);
        assert_eq!(toggle_intent(&running), HudIntent::Pause);
        let paused = HudState::Paused {
            mode: Mode::Dictate,
            elapsed_ms: 1_000,
        };
        assert_eq!(toggle_intent(&paused), HudIntent::Resume);
    }

    #[test]
    fn level_history_drives_bars_newest_right() {
        assert_eq!(history_bar_heights(&[]), [WAVE_MIN_H; WAVE_BARS]);
        let heights = history_bar_heights(&[0.5, 1.0]);
        assert_eq!(heights[WAVE_BARS - 1], level_height(1.0));
        assert_eq!(heights[WAVE_BARS - 2], level_height(0.5));
        assert_eq!(heights[0], WAVE_MIN_H);
        // More than 13 levels: only the newest 13 are drawn.
        let long: Vec<f32> = (0..20).map(|i| i as f32 / 19.0).collect();
        let heights = history_bar_heights(&long);
        assert_eq!(heights[0], level_height(7.0 / 19.0));
        assert_eq!(heights[WAVE_BARS - 1], level_height(1.0));
        assert_eq!(WAVE_MAX_H, level_height(1.0));
    }

    #[test]
    fn wave_history_only_on_listening_with_samples() {
        let mut state = dictate(None);
        assert_eq!(wave_history(&state), None);
        if let HudState::ListeningDictate { level_history, .. } = &mut state {
            *level_history = vec![0.2, 0.4];
        }
        assert_eq!(wave_history(&state), Some(&[0.2, 0.4][..]));
        assert_eq!(wave_history(&HudState::Cancelled), None);
    }

    #[test]
    fn word_spans_keep_only_the_tail() {
        // The last 9 chars of "one two three four" are "hree four".
        let spans = word_spans("one two three four", &[], Some(18), 9);
        assert_eq!(
            spans,
            vec![WordSpan {
                text: "hree four".into(),
                style: SpanStyle::Confirmed,
            }]
        );
        let spans = word_spans("one two three four", &[], None, 9);
        assert_eq!(spans.last().map(|s| s.style), Some(SpanStyle::Provisional));
        assert_eq!(spans.last().map(|s| s.text.as_str()), Some(" four"));
        assert!(word_spans("", &[], None, 90).is_empty());
    }

    #[test]
    fn wave_heights_follow_the_level() {
        for i in 0..WAVE_BARS {
            assert_eq!(wave_height(0.0, i), WAVE_MIN_H);
            let h = wave_height(1.0, i);
            assert!((WAVE_MIN_H..=WAVE_MAX_H).contains(&h), "bar {i}: {h}");
        }
        assert_eq!(wave_height(1.0, 6), WAVE_MAX_H);
        assert_eq!(wave_height(3.0, 6), wave_height(1.0, 6));
        assert!(wave_height(0.5, 6) > wave_height(0.2, 6));
        assert_eq!(wave_alpha(6), 1.0);
        assert!((wave_alpha(0) - 0.45).abs() < 1e-6);
        assert_eq!(wave_level(&dictate(None)), Some(0.7));
        assert_eq!(
            wave_level(&HudState::Decoding {
                mode: Mode::Dictate,
                finishing_load: false,
            }),
            None
        );
    }

    #[test]
    fn orb_maps_each_state_family() {
        assert_eq!(orb(&dictate(None)), HudOrb::Mic);
        assert_eq!(
            orb(&HudState::Confirm {
                command: "x".into(),
                first_step: "y".into(),
            }),
            HudOrb::Command
        );
        assert_eq!(
            orb(&HudState::Inserted {
                words: 1,
                latency_ms: None,
                confidence: None,
            }),
            HudOrb::Done
        );
        assert_eq!(orb(&HudState::Cancelled), HudOrb::Cancel);
        assert_eq!(orb(&HudState::NoCommandMatched), HudOrb::Info);
        assert_eq!(orb(&HudState::ModelMissing), HudOrb::Error);
        assert_eq!(
            orb(&HudState::ModelDownloading { percent: 1 }),
            HudOrb::Download
        );
    }

    #[test]
    fn controls_and_row_form_follow_the_session() {
        let mut hands_free = dictate(None);
        assert!(!shows_controls(&hands_free));
        if let HudState::ListeningDictate {
            hands_free: flag, ..
        } = &mut hands_free
        {
            *flag = true;
        }
        assert!(shows_controls(&hands_free));
        assert!(is_row(&hands_free));
        assert!(!is_row(&HudState::Cancelled));
        assert!(!is_row(&HudState::ModelReady));
    }

    #[test]
    fn confidence_and_partial_accessors() {
        assert_eq!(
            confidence(&HudState::Inserted {
                words: 2,
                latency_ms: None,
                confidence: Some(0.9),
            }),
            Some(0.9)
        );
        assert_eq!(confidence(&HudState::Cancelled), None);
        assert_eq!(partial_text(&dictate(Some("   "))), None);
        assert_eq!(partial_text(&dictate(Some("hi"))), Some("hi"));
        assert_eq!(partial_text(&dictate(None)), None);
    }

    #[test]
    fn every_sample_renders() {
        // The gallery shows every sample: each one must map without panicking.
        let samples = all_samples();
        assert!(samples.len() >= 27, "one sample per HUD state");
        for (label, state) in &samples {
            let m = render_model(state, &KeyLabels::default());
            assert!(!m.primary_text.is_empty(), "{label}");
            let _ = orb(state);
            let _ = word_spans(
                partial_text(state).unwrap_or(""),
                &[],
                None,
                LIVE_TAIL_CHARS,
            );
        }
    }
}
