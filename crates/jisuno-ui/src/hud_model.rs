//! The overlay's state model: every state it draws, the exact copy of each,
//! and the button that fixes a problem (`app-ui.md` §3).
//!
//! Pure: no GPUI dependency, so Linux CI builds and tests this module.
//! The GPUI view (`hud_view`, macOS and Linux) renders [`HudModel`] and the
//! pill helpers below (waveform, score badge, live-text spans).

use crate::status_model::Fix;
use crate::tokens::{format_countdown, CONFIDENCE_SURE, CONFIDENCE_UNSURE};

/// Everything the listening row shows. `confidence`, `word_confidence` and
/// `stable_len` feed the score badge and the word colours (see
/// [`word_spans`]); `None` or empty means the model reported nothing.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Listening {
    /// Microphone level, 0..=1.
    pub level: f32,
    /// Load progress, 0..=1, while the model loads under speech.
    pub loading: Option<f32>,
    pub partial: Option<String>,
    /// Time left, once the dictation limit is near.
    pub countdown_ms: Option<u64>,
    /// The input is a Bluetooth microphone: say so once.
    pub bluetooth: bool,
    /// The saved microphone that is not connected.
    pub missing_device: Option<String>,
    /// Utterance confidence, 0..=1.
    pub confidence: Option<f32>,
    /// Per-word confidence, aligned with the words of `partial`.
    pub word_confidence: Vec<f32>,
    /// Characters of `partial` that are confirmed (the rest may still change).
    pub stable_len: Option<usize>,
    /// Recent levels, oldest first; only the newest [`WAVE_BARS`] are drawn.
    /// Empty means no history: the waveform falls back to `level`.
    pub level_history: Vec<f32>,
}

/// One thing went wrong. Where Jisuno can fix it, the overlay shows the
/// button (see [`Problem::fix`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// macOS: the microphone permission is off. `refused` means macOS will
    /// not ask again, so the switch is in System Settings.
    MicrophoneOff { refused: bool },
    /// macOS: Accessibility is off, so the text could not go in.
    AccessibilityOff,
    /// Linux: `wtype` is missing, so the text could not go in.
    TextToolsMissing,
    /// No microphone opened.
    NoMicrophone,
    /// The speech model is not downloaded. The microphone does not open.
    ModelMissing,
    /// The app that had the cursor lost focus before the text was ready.
    FocusLost,
    /// Secure Input is on: another app has a password field open.
    SecureInput { app: String },
    /// A settings file error, or any other notice in full words.
    Notice(String),
}

impl Problem {
    fn copy(&self) -> String {
        match self {
            Self::MicrophoneOff { .. } => "The microphone is off for Jisuno".into(),
            Self::AccessibilityOff => "Accessibility is off. The text is in Recent".into(),
            Self::TextToolsMissing => "wtype is missing. The text is in Recent".into(),
            Self::NoMicrophone => "No microphone found".into(),
            Self::ModelMissing => "The speech model is missing".into(),
            Self::FocusLost => "No app took the text. It is in Recent".into(),
            Self::SecureInput { app } => format!("Key paused: {app} has a password field open"),
            Self::Notice(text) => text.clone(),
        }
    }

    /// What the button on this problem does.
    pub fn fix(&self) -> Option<Fix> {
        match self {
            Self::MicrophoneOff { refused } => Some(Fix::microphone(*refused)),
            Self::AccessibilityOff => Some(Fix::Accessibility),
            Self::TextToolsMissing => Some(Fix::TextTools),
            Self::ModelMissing => Some(Fix::DownloadModel),
            Self::NoMicrophone | Self::FocusLost | Self::SecureInput { .. } | Self::Notice(_) => {
                None
            }
        }
    }

    /// The button's words. Shorter than in the panel: the overlay is one line.
    fn fix_label(fix: Fix) -> &'static str {
        match fix {
            Fix::Microphone | Fix::MicrophoneSettings | Fix::Accessibility => "Turn on",
            Fix::TextTools => "Install",
            Fix::DownloadModel => "Download",
            Fix::ConnectKey => "Connect",
        }
    }

    fn dismiss_after_ms(&self) -> u64 {
        match self {
            Self::SecureInput { .. } => 3000,
            _ if self.fix().is_some() => 6000,
            Self::Notice(_) => 6000,
            _ => 4000,
        }
    }
}

/// Every state of the overlay. One replaces the last.
#[derive(Debug, Clone, PartialEq)]
pub enum HudState {
    /// The key is down.
    Listening(Listening),
    /// The key is up. `finishing_load` selects the meta copy.
    Decoding {
        finishing_load: bool,
    },
    /// The text is in. `latency_ms` is `Some` only when `theme.json`
    /// `hud.show_latency` is on.
    Inserted {
        words: u32,
        latency_ms: Option<u64>,
        confidence: Option<f32>,
    },
    /// Esc while listening.
    Cancelled,
    Problem(Problem),
    /// A dictation started while the model downloads. The microphone does not open.
    ModelDownloading {
        percent: u32,
    },
    /// A load finished with no dictation running.
    ModelReady,
}

/// The state's colour. The overlay is always dark, so these are the
/// `HUD_TOKENS`, not the palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudAccent {
    Dictate,
    Ok,
    Error,
    Neutral,
    Processing,
}

/// The round mark at the left of the pill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HudOrb {
    /// Recording: violet gradient, white microphone.
    Mic,
    /// Decoding or downloading: a ring with a brighter, turning arc.
    Ring,
    /// Done: filled green circle with a check.
    Done,
    /// Failure: red ring with `!`.
    Error,
    /// Cancelled: red ring with a cross.
    Cancel,
}

/// What the view draws for a state: one line of copy and its marks. The live
/// text and the notes under it come from the [`Listening`] value.
#[derive(Debug, Clone, PartialEq)]
pub struct HudModel {
    pub accent: HudAccent,
    pub orb: HudOrb,
    pub title: String,
    pub meta: Option<String>,
    /// 0..=1 for the thin load or download bar.
    pub progress: Option<f32>,
    /// The fix button: its words and what it does.
    pub fix: Option<(&'static str, Fix)>,
    /// `None` stays until the next state.
    pub dismiss_after_ms: Option<u64>,
}

/// Map a state to what the overlay draws.
pub fn render_model(state: &HudState) -> HudModel {
    let base = |accent, orb, title: String, dismiss_after_ms| HudModel {
        accent,
        orb,
        title,
        meta: None,
        progress: None,
        fix: None,
        dismiss_after_ms,
    };
    match state {
        HudState::Listening(listening) => HudModel {
            meta: Some(match (listening.countdown_ms, listening.loading) {
                (Some(left), _) => format_countdown(left),
                (None, Some(_)) => "loading the model while you speak".into(),
                (None, None) => "let go to insert · Esc cancels".into(),
            }),
            progress: listening.loading,
            ..base(HudAccent::Dictate, HudOrb::Mic, "Listening…".into(), None)
        },
        HudState::Decoding { finishing_load } => HudModel {
            meta: Some(if *finishing_load {
                "finishing model load".into()
            } else {
                "decoding".into()
            }),
            ..base(
                HudAccent::Processing,
                HudOrb::Ring,
                "Processing…".into(),
                None,
            )
        },
        HudState::Inserted {
            words, latency_ms, ..
        } => HudModel {
            meta: latency_ms.map(|ms| format!("{ms} ms")),
            ..base(
                HudAccent::Ok,
                HudOrb::Done,
                format!(
                    "Inserted {words} {}",
                    if *words == 1 { "word" } else { "words" }
                ),
                Some(1200),
            )
        },
        HudState::Cancelled => base(
            HudAccent::Neutral,
            HudOrb::Cancel,
            "Cancelled".into(),
            Some(700),
        ),
        HudState::Problem(problem) => HudModel {
            fix: problem.fix().map(|fix| (Problem::fix_label(fix), fix)),
            ..base(
                HudAccent::Error,
                HudOrb::Error,
                problem.copy(),
                Some(problem.dismiss_after_ms()),
            )
        },
        HudState::ModelDownloading { percent } => HudModel {
            progress: Some((*percent).min(100) as f32 / 100.0),
            ..base(
                HudAccent::Dictate,
                HudOrb::Ring,
                format!("Model downloading · {percent}%"),
                None,
            )
        },
        HudState::ModelReady => base(HudAccent::Ok, HudOrb::Done, "Model ready".into(), Some(900)),
    }
}

impl Listening {
    /// The live text, when it has any words.
    pub fn text(&self) -> Option<&str> {
        self.partial
            .as_deref()
            .filter(|text| !text.trim().is_empty())
    }

    /// The small lines under the live text.
    pub fn notes(&self) -> Vec<String> {
        let mut notes = Vec::new();
        if self.bluetooth {
            notes.push("Bluetooth mic: lower quality, more delay".into());
        }
        if let Some(name) = &self.missing_device {
            notes.push(format!("Mic \"{name}\" not found · using system input"));
        }
        notes
    }
}

impl HudState {
    /// The listening value, while the key is down.
    pub fn listening(&self) -> Option<&Listening> {
        match self {
            Self::Listening(listening) => Some(listening),
            _ => None,
        }
    }

    /// The score the badge shows. `None` hides the badge.
    pub fn confidence(&self) -> Option<f32> {
        match self {
            Self::Listening(listening) => listening.confidence,
            Self::Inserted { confidence, .. } => *confidence,
            _ => None,
        }
    }

    /// The row form (52 pt, with the waveform) versus the chip form (44 pt,
    /// one line of copy).
    pub fn is_row(&self) -> bool {
        matches!(self, Self::Listening(_) | Self::Decoding { .. })
    }
}

/// The score as a whole percent, round half up, clamped to 0..=100
/// (`0.98` gives `98%`).
pub fn badge_text(c: f32) -> String {
    let pct = (c.clamp(0.0, 1.0) * 100.0 + 0.5).floor() as u32;
    format!("{pct}%")
}

/// How sure the model is of one word. Three levels, three looks: white,
/// yellow, and red with an underline (so the levels do not depend on colour
/// alone).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WordLevel {
    Sure,
    Unsure,
    VeryUnsure,
}

impl WordLevel {
    /// The level's name for a bar item (`jisuno ctl recent`).
    pub fn id(self) -> &'static str {
        match self {
            Self::Sure => "sure",
            Self::Unsure => "unsure",
            Self::VeryUnsure => "very-unsure",
        }
    }
}

/// The level of a word's score: sure from [`CONFIDENCE_SURE`], very unsure
/// below [`CONFIDENCE_UNSURE`]. NaN is very unsure.
pub fn word_level(c: f32) -> WordLevel {
    if c >= CONFIDENCE_SURE {
        WordLevel::Sure
    } else if c >= CONFIDENCE_UNSURE {
        WordLevel::Unsure
    } else {
        WordLevel::VeryUnsure
    }
}

/// Keep the tail of a long partial text: the HUD must show the newest words
/// (the row clips; the view truncates instead).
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
/// long sessions.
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

/// How one run of live text is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpanStyle {
    /// Settled words the model is sure of.
    Settled,
    /// The tail the model may still revise: soft, italic.
    Provisional,
    /// Slightly unsure: yellow.
    Unsure,
    /// Very unsure: red, underlined.
    VeryUnsure,
}

/// A run of text with one style. Adjacent runs of one style merge.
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
/// (the model gave no split). An unsure word keeps its colour even while it is
/// provisional. The space before a word takes the word's base style, so an
/// underline never covers it. Trailing whitespace is dropped.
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
            SpanStyle::Settled
        };
        let style = match word_confidence.get(i).map(|&c| word_level(c)) {
            Some(WordLevel::VeryUnsure) => SpanStyle::VeryUnsure,
            Some(WordLevel::Unsure) => SpanStyle::Unsure,
            Some(WordLevel::Sure) | None => base,
        };
        let start = start.max(offset);
        push_span(&mut out, &text[cursor..start], base);
        push_span(&mut out, &text[start..end], style);
        cursor = end;
    }
    out
}

/// The runs of a finished text (Recent, the Setup try box): nothing is
/// provisional any more, only the unsure words are marked.
pub fn finished_spans(text: &str, word_confidence: &[f32]) -> Vec<WordSpan> {
    word_spans(text, word_confidence, Some(usize::MAX), usize::MAX)
}

fn push_span(out: &mut Vec<WordSpan>, text: &str, style: SpanStyle) {
    if text.is_empty() {
        return;
    }
    match out.last_mut() {
        Some(last) if last.style == style => last.text.push_str(text),
        _ => out.push(WordSpan {
            text: text.to_string(),
            style,
        }),
    }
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

/// The name of the scrolling-transcript sample in [`all_samples`].
pub const LONG_SAMPLE_NAME: &str = "long text scrolls";

/// A dictation with more words than the transcript area shows, so it scrolls
/// with the newest words at the bottom.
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

/// One sample of every state, for the snapshots.
pub fn all_samples() -> Vec<(&'static str, HudState)> {
    const FOX: &str = "the quick brown fox jumps over the lazy dog";
    let listen = |level: f32, partial: Option<&str>| Listening {
        level,
        partial: partial.map(str::to_string),
        ..Listening::default()
    };
    let state = HudState::Listening;
    let problem = HudState::Problem;
    vec![
        ("hold to dictate", state(listen(0.7, None))),
        (
            "level history",
            state(Listening {
                level_history: vec![
                    0.1, 0.3, 0.2, 0.5, 0.8, 0.6, 0.9, 0.7, 0.4, 0.6, 0.3, 0.5, 0.6,
                ],
                ..listen(0.6, None)
            }),
        ),
        (
            "live words",
            state(Listening {
                confidence: Some(0.97),
                stable_len: Some(20),
                ..listen(0.8, Some(FOX))
            }),
        ),
        (
            "word levels",
            state(Listening {
                confidence: Some(0.82),
                word_confidence: vec![0.97, 0.95, 0.42, 0.96, 0.63, 0.93, 0.97, 0.9, 0.95],
                stable_len: Some(40),
                ..listen(0.8, Some(FOX))
            }),
        ),
        (
            "last 15 seconds",
            state(Listening {
                countdown_ms: Some(15_000),
                ..listen(0.5, Some("still talking after almost two minutes"))
            }),
        ),
        (
            "model loads while you speak",
            state(Listening {
                loading: Some(0.4),
                ..listen(0.4, None)
            }),
        ),
        (
            "bluetooth microphone",
            state(Listening {
                bluetooth: true,
                ..listen(0.6, Some("dictating over bluetooth"))
            }),
        ),
        (
            "saved microphone missing",
            state(Listening {
                missing_device: Some("Scarlett 2i2".into()),
                ..listen(0.6, None)
            }),
        ),
        (
            LONG_SAMPLE_NAME,
            state(listen(0.6, Some(LONG_TRANSCRIPT_SAMPLE))),
        ),
        (
            "processing",
            HudState::Decoding {
                finishing_load: false,
            },
        ),
        (
            "processing while the model loads",
            HudState::Decoding {
                finishing_load: true,
            },
        ),
        (
            "inserted",
            HudState::Inserted {
                words: 9,
                latency_ms: None,
                confidence: None,
            },
        ),
        (
            "inserted with score and time",
            HudState::Inserted {
                words: 9,
                latency_ms: Some(142),
                confidence: Some(0.98),
            },
        ),
        ("cancelled", HudState::Cancelled),
        ("model ready", HudState::ModelReady),
        (
            "model downloading",
            HudState::ModelDownloading { percent: 42 },
        ),
        (
            "microphone off",
            problem(Problem::MicrophoneOff { refused: false }),
        ),
        ("accessibility off", problem(Problem::AccessibilityOff)),
        ("text tools missing", problem(Problem::TextToolsMissing)),
        ("model missing", problem(Problem::ModelMissing)),
        ("no microphone", problem(Problem::NoMicrophone)),
        ("focus lost", problem(Problem::FocusLost)),
        (
            "password field open",
            problem(Problem::SecureInput {
                app: "Terminal".into(),
            }),
        ),
        (
            "settings file error",
            problem(Problem::Notice(
                "keybindings.json:12: unknown key \"hald\" · using last good config".into(),
            )),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listen(partial: Option<&str>) -> Listening {
        Listening {
            level: 0.7,
            partial: partial.map(str::to_string),
            ..Listening::default()
        }
    }

    fn listening_model(listening: Listening) -> HudModel {
        render_model(&HudState::Listening(listening))
    }

    #[test]
    fn listening_says_how_to_finish() {
        let model = listening_model(listen(None));
        assert_eq!((model.accent, model.orb), (HudAccent::Dictate, HudOrb::Mic));
        assert_eq!(model.title, "Listening…");
        assert_eq!(
            model.meta.as_deref(),
            Some("let go to insert · Esc cancels")
        );
        assert_eq!((model.progress, model.dismiss_after_ms), (None, None));
    }

    #[test]
    fn countdown_wins_over_the_load_note() {
        let mut listening = listen(Some("words"));
        listening.loading = Some(0.4);
        let model = listening_model(listening.clone());
        assert_eq!(
            model.meta.as_deref(),
            Some("loading the model while you speak")
        );
        assert_eq!(model.progress, Some(0.4));
        listening.countdown_ms = Some(15_000);
        assert_eq!(
            listening_model(listening).meta.as_deref(),
            Some("0:15 left")
        );
    }

    #[test]
    fn notes_and_blank_text() {
        let listening = Listening {
            bluetooth: true,
            missing_device: Some("Scarlett 2i2".into()),
            ..listen(Some("  "))
        };
        assert_eq!(listening.text(), None);
        assert_eq!(
            listening.notes(),
            [
                "Bluetooth mic: lower quality, more delay",
                "Mic \"Scarlett 2i2\" not found · using system input",
            ]
        );
    }

    #[test]
    fn result_copy() {
        let inserted = |words, latency_ms| {
            render_model(&HudState::Inserted {
                words,
                latency_ms,
                confidence: None,
            })
        };
        assert_eq!(inserted(9, None).title, "Inserted 9 words");
        assert_eq!(inserted(9, None).dismiss_after_ms, Some(1200));
        assert_eq!(inserted(1, Some(142)).title, "Inserted 1 word");
        assert_eq!(inserted(1, Some(142)).meta.as_deref(), Some("142 ms"));
        let cancelled = render_model(&HudState::Cancelled);
        assert_eq!(cancelled.title, "Cancelled");
        assert_eq!(cancelled.dismiss_after_ms, Some(700));
        let loading = render_model(&HudState::Decoding {
            finishing_load: true,
        });
        assert_eq!(loading.meta.as_deref(), Some("finishing model load"));
        let download = render_model(&HudState::ModelDownloading { percent: 42 });
        assert_eq!(download.title, "Model downloading · 42%");
        assert_eq!(download.progress, Some(0.42));
    }

    /// Every problem Jisuno can fix carries its button, and stays up long
    /// enough to press it.
    #[test]
    fn problems_carry_their_fix() {
        let cases = [
            (
                Problem::MicrophoneOff { refused: false },
                Some(("Turn on", Fix::Microphone)),
            ),
            (
                Problem::MicrophoneOff { refused: true },
                Some(("Turn on", Fix::MicrophoneSettings)),
            ),
            (
                Problem::AccessibilityOff,
                Some(("Turn on", Fix::Accessibility)),
            ),
            (Problem::TextToolsMissing, Some(("Install", Fix::TextTools))),
            (
                Problem::ModelMissing,
                Some(("Download", Fix::DownloadModel)),
            ),
            (Problem::NoMicrophone, None),
            (Problem::FocusLost, None),
            (Problem::SecureInput { app: "x".into() }, None),
            (Problem::Notice("settings.json:3: x".into()), None),
        ];
        for (problem, fix) in cases {
            let model = render_model(&HudState::Problem(problem.clone()));
            assert_eq!(model.fix, fix, "{problem:?}");
            if fix.is_some() {
                assert_eq!(model.dismiss_after_ms, Some(6000), "{problem:?}");
            }
        }
        let secure = render_model(&HudState::Problem(Problem::SecureInput {
            app: "Terminal".into(),
        }));
        assert_eq!(
            secure.title,
            "Key paused: Terminal has a password field open"
        );
        assert_eq!(secure.dismiss_after_ms, Some(3000));
    }

    #[test]
    fn word_levels_follow_the_two_limits() {
        assert_eq!(word_level(0.98), WordLevel::Sure);
        assert_eq!(word_level(0.7), WordLevel::Sure);
        assert_eq!(word_level(0.69), WordLevel::Unsure);
        assert_eq!(word_level(0.5), WordLevel::Unsure);
        assert_eq!(word_level(0.49), WordLevel::VeryUnsure);
        assert_eq!(word_level(f32::NAN), WordLevel::VeryUnsure);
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
                    style: SpanStyle::Settled,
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
                    style: SpanStyle::Settled,
                },
                WordSpan {
                    text: " world".into(),
                    style: SpanStyle::Provisional,
                },
            ]
        );
    }

    #[test]
    fn unsure_words_keep_their_colour_and_split_runs() {
        let spans = word_spans("one two three four", &[0.95, 0.6, 0.3, 0.95], None, 90);
        let styles: Vec<_> = spans.iter().map(|s| (s.text.as_str(), s.style)).collect();
        assert_eq!(
            styles,
            vec![
                ("one ", SpanStyle::Settled),
                ("two", SpanStyle::Unsure),
                (" ", SpanStyle::Settled),
                ("three", SpanStyle::VeryUnsure),
                (" four", SpanStyle::Provisional),
            ]
        );
    }

    #[test]
    fn a_finished_text_has_no_provisional_words() {
        let spans = finished_spans("alpha beta gamma", &[0.9, 0.2]);
        let styles: Vec<_> = spans.iter().map(|s| (s.text.as_str(), s.style)).collect();
        assert_eq!(
            styles,
            vec![
                ("alpha ", SpanStyle::Settled),
                ("beta", SpanStyle::VeryUnsure),
                (" gamma", SpanStyle::Settled),
            ]
        );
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
    fn word_spans_keep_only_the_tail() {
        // The last 9 chars of "one two three four" are "hree four".
        let spans = word_spans("one two three four", &[], Some(18), 9);
        assert_eq!(
            spans,
            vec![WordSpan {
                text: "hree four".into(),
                style: SpanStyle::Settled,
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
    }

    #[test]
    fn every_sample_renders() {
        for (label, state) in all_samples() {
            assert!(!render_model(&state).title.is_empty(), "{label}");
        }
        assert!(all_samples()
            .iter()
            .any(|(label, _)| *label == LONG_SAMPLE_NAME));
    }

    #[test]
    fn rows_are_the_working_states() {
        assert!(HudState::Listening(listen(None)).is_row());
        assert!(HudState::Decoding {
            finishing_load: false
        }
        .is_row());
        assert!(!HudState::Cancelled.is_row());
        assert!(!HudState::ModelReady.is_row());
    }
}
