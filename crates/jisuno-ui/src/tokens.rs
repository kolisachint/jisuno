//! Theme tokens: the light and dark palettes, Jisuno's violet accent, and the
//! type, spacing and size scales from `app-ui.md` §1.
//!
//! Pure: no GPUI dependency, so Linux CI builds and tests this module.

use anyhow::{anyhow, Result};

/// One Quiet palette: every hex exactly as `app-ui.md` §1.1 lists it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub bg: u32,
    pub panel: u32,
    pub ground: u32,
    pub code_bg: u32,
    pub popover: u32,
    pub border: u32,
    pub text: u32,
    pub soft: u32,
    pub selected: u32,
    pub chip: u32,
    pub chip_line: u32,
    pub caution: u32,
    pub ok: u32,
    pub warning: u32,
}

/// Jisuno light (`theme.json` `jisuno-light`): a cool, faintly violet
/// neutral set so the violet accent reads as part of the surface (§1.1).
pub const QUIET_LIGHT: Palette = Palette {
    bg: 0xffffff,
    panel: 0xfbfaff,
    ground: 0xf3f1f9,
    code_bg: 0xf8f7fc,
    popover: 0xfdfcff,
    border: 0xe6e2f0,
    text: 0x1c1a26,
    soft: 0x625d73,
    selected: 0xece6fd,
    chip: 0xf4f2fa,
    chip_line: 0xe0dcec,
    caution: 0xc4314b,
    ok: 0x1f7a4a,
    warning: 0x9a5b00,
};

/// Jisuno dark (`theme.json` `jisuno-dark`, the default): deep violet-black
/// glass, as in the v4 mock (§1.1).
pub const QUIET_DARK: Palette = Palette {
    bg: 0x15131f,
    panel: 0x1d1a2b,
    ground: 0x0f0d18,
    code_bg: 0x1a1726,
    popover: 0x1b1828,
    border: 0x2d2940,
    text: 0xece9f5,
    soft: 0x9b96ad,
    selected: 0x2e2550,
    chip: 0x241f35,
    chip_line: 0x3a3452,
    caution: 0xff7b8a,
    ok: 0x4ade80,
    warning: 0xfbbf24,
};

/// Jisuno's accent fill (toggles, progress, the selected card), the same in
/// both palettes (§1.1).
pub const DICTATE_FILL: u32 = 0x8b5cf6;
/// The accent as text or glyph: at least 4.5:1 on the palette (§1.1).
pub const DICTATE_TEXT_LIGHT: u32 = 0x6d28d9;
pub const DICTATE_TEXT_DARK: u32 = 0xc4b5fd;
/// Primary buttons: deeper than the accent, so the white label reads on both
/// palettes.
pub const BUTTON_FILL: u32 = 0x7c3aed;
pub const BUTTON_FILL_HOVER: u32 = 0x6d28d9;

/// The HUD pill is always dark glass, whatever the palette (§3). One
/// colour per state: listening violet, processing blue, done green, error red.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudTokens {
    /// Pill fill, drawn at `bg_alpha` over the desktop.
    pub bg: u32,
    pub bg_alpha: f32,
    /// 1 px rim, white at `rim_alpha`.
    pub rim_alpha: f32,
    pub text: u32,
    pub soft: u32,
    pub chip: u32,
    pub dictate: u32,
    /// Deep end of the dictate orb gradient.
    pub dictate_deep: u32,
    pub processing: u32,
    pub ok: u32,
    pub err: u32,
    /// Slightly unsure words.
    pub unsure: u32,
    /// The label on the light fix button.
    pub on_light: u32,
    /// Glow around the pill in the state colour, at this alpha.
    pub glow_alpha: f32,
}

pub const HUD_TOKENS: HudTokens = HudTokens {
    bg: 0x141122,
    bg_alpha: 0.94,
    rim_alpha: 0.09,
    text: 0xf5f3ff,
    soft: 0x9e98b5,
    chip: 0x26213a,
    dictate: 0xa78bfa,
    dictate_deep: 0x7c3aed,
    processing: 0x60a5fa,
    ok: 0x4ade80,
    err: 0xf87171,
    unsure: 0xfbbf24,
    on_light: 0x1b1630,
    glow_alpha: 0.35,
};

/// Word scores: sure (white) from 0.70, slightly unsure (yellow) from 0.50,
/// very unsure (red, underlined) below.
pub const CONFIDENCE_SURE: f32 = 0.70;
pub const CONFIDENCE_UNSURE: f32 = 0.50;

/// The UI family for view text: SF Pro on macOS (the system face, by name),
/// Inter elsewhere (fontconfig resolves it; installed as `fonts-inter`).
pub fn ui_font() -> &'static str {
    if cfg!(target_os = "macos") {
        "SF Pro"
    } else {
        "Inter"
    }
}

/// The mono family for meta and countdown text: SF Mono on macOS, JetBrains
/// Mono elsewhere (installed as `fonts-jetbrains-mono`).
pub fn mono_font() -> &'static str {
    if cfg!(target_os = "macos") {
        "SF Mono"
    } else {
        "JetBrains Mono"
    }
}

/// Type roles from §1.2: size and line height in px. macOS system fonts (SF Pro / SF Mono); nothing
/// is bundled, so no font files ship here. [`ui_font`] / [`mono_font`] give
/// the family names per platform.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TypeRole {
    pub size: f32,
    pub line: f32,
}

pub const DISPLAY: TypeRole = TypeRole {
    size: 20.0,
    line: 26.0,
};
pub const TITLE: TypeRole = TypeRole {
    size: 15.0,
    line: 22.0,
};
pub const BODY: TypeRole = TypeRole {
    size: 13.0,
    line: 18.0,
};
pub const CAPTION: TypeRole = TypeRole {
    size: 12.0,
    line: 16.0,
};
pub const MONO: TypeRole = TypeRole {
    size: 12.0,
    line: 18.0,
};
pub const KBD: TypeRole = TypeRole {
    size: 11.0,
    line: 14.0,
};

/// Base rem size in px. GPUI's default rem is 16 px, so [`u`] maps a
/// design value in px to the same rem count: `u(13.0)` renders 13 px at
/// 100 % and scales with the window's rem size (Settings zoom).
pub const REM_PX: f32 = 16.0;

/// A design length in px as rems, so it follows the window's rem size.
/// Views that zoom (Settings) and the shared components use this instead of
/// `px` so `Window::set_rem_size` scales the whole view.
pub fn u(px_value: f32) -> gpui::Rems {
    gpui::rems(px_value / REM_PX)
}

/// Settings zoom: the step, the bounds and the default (1.0 = 100 %).
pub const ZOOM_STEP: f32 = 0.1;
pub const ZOOM_MIN: f32 = 0.7;
pub const ZOOM_MAX: f32 = 2.0;

/// Clamp a zoom factor to [`ZOOM_MIN`]..=[`ZOOM_MAX`], rounded to the step.
pub fn clamp_zoom(zoom: f32) -> f32 {
    let stepped = (zoom / ZOOM_STEP).round() * ZOOM_STEP;
    stepped.clamp(ZOOM_MIN, ZOOM_MAX)
}

/// Spacing (§1.3): 4 px grid, controls at least 26 px high.
pub const GRID: f32 = 4.0;
pub const CONTROL_MIN_H: f32 = 26.0;

/// Window sizes (§4 panel, §6 Setup).
pub const POPOVER_W: f32 = 324.0;
pub const POPOVER_PAD: f32 = 10.0;
pub const SETUP_W: f32 = 560.0;
pub const SETUP_H: f32 = 580.0;

/// HUD pill geometry (spec A): a capsule, 52 pt row or 44 pt chip, radius
/// half the height; the live-text area below a row uses radius 22.
pub const HUD_PILL_MIN_W: f32 = 240.0;
pub const HUD_MAX_W: f32 = 640.0;
pub const HUD_BAR_H: f32 = 3.0;
pub const HUD_ROW_H: f32 = 52.0;
pub const HUD_CHIP_H: f32 = 44.0;
pub const HUD_PILL_PAD_L: f32 = 8.0;
pub const HUD_PILL_PAD_R: f32 = 14.0;
pub const HUD_TEXT_RADIUS: f32 = 22.0;
/// The pill hangs this far below the notch or menu bar.
pub const HUD_PILL_TOP_GAP: f32 = 8.0;
pub const HUD_ORB: f32 = 36.0;
pub const HUD_CHIP_ORB: f32 = 28.0;
pub const HUD_WAVE_BAR_W: f32 = 3.0;
pub const HUD_WAVE_GAP: f32 = 3.0;
pub const HUD_BADGE_H: f32 = 22.0;
pub const HUD_FIX_H: f32 = 26.0;
/// The load bar sits along the bottom of the pill, inset from the sides.
pub const HUD_LOAD_INSET: f32 = 18.0;
pub const HUD_LOAD_BOTTOM: f32 = 5.0;
/// Shadow: a soft drop (0, 8, 24) at black 45 %, then the state glow (blur 22).
pub const HUD_SHADOW_ALPHA: f32 = 0.45;
/// The live transcript under the row: its width (the pill stays this wide
/// while words arrive, so it does not jump), and the most it grows before it
/// scrolls (ten BODY lines). Longer sessions scroll; the newest words stay in
/// view unless the user scrolls back.
pub const HUD_TEXT_MAX_W: f32 = 600.0;
pub const HUD_TRANSCRIPT_MAX_H: f32 = 180.0;
/// The HUD window: the pill's max width plus room for the glow, and the row
/// plus the full transcript area and two note lines under it.
pub const HUD_WINDOW_W: f32 = 680.0;
pub const HUD_WINDOW_H: f32 = 320.0;

/// Radii (§1.3).
pub const RADIUS_KBD: f32 = 4.0;
pub const RADIUS_CONTROL: f32 = 6.0;
pub const RADIUS_BUTTON: f32 = 7.0;
pub const RADIUS_NOTICE: f32 = 8.0;
pub const RADIUS_WINDOW: f32 = 14.0;

/// One turn of the working ring, in ms.
pub const SPIN_MS: u64 = 1000;

/// Parse `#rrggbb` (the `#` may be omitted); `None` when it is not one.
pub fn parse_hex(text: &str) -> Option<u32> {
    let text = text.strip_prefix('#').unwrap_or(text);
    (text.len() == 6 && text.chars().all(|c| c.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(text, 16).ok())
        .flatten()
}

fn channel(v: u32, shift: u32) -> f32 {
    ((v >> shift) & 0xff) as f32 / 255.0
}

fn luminance(hex: u32) -> f32 {
    let linear = |x: f32| {
        if x <= 0.03928 {
            x / 12.92
        } else {
            ((x + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(channel(hex, 16))
        + 0.7152 * linear(channel(hex, 8))
        + 0.0722 * linear(channel(hex, 0))
}

/// WCAG contrast ratio of two hex colours: at least 4.5 for body text.
pub fn contrast(a: u32, b: u32) -> f32 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn rgb_to_hsl(hex: u32) -> (f32, f32, f32) {
    let (r, g, b) = (channel(hex, 16), channel(hex, 8), channel(hex, 0));
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    if max == min {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } / 6.0;
    (h, s, l)
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> u32 {
    if s == 0.0 {
        let c = (l * 255.0).round() as u32;
        return (c << 16) | (c << 8) | c;
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let f = |t: f32| {
        let t = if t < 0.0 {
            t + 1.0
        } else if t > 1.0 {
            t - 1.0
        } else {
            t
        };
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    let c = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u32;
    (c(f(h + 1.0 / 3.0)) << 16) | (c(f(h)) << 8) | c(f(h - 1.0 / 3.0))
}

/// `color`, darkened on a light ground or lightened on a dark one, just
/// enough to read on `bg` at `ratio`: inkuno's `reach` rule (§1.1).
pub fn reach(color: u32, bg: u32, ratio: f32) -> u32 {
    let step = if luminance(bg) > 0.18 { -0.02 } else { 0.02 };
    let (h, s, mut l) = rgb_to_hsl(color);
    while contrast(hsl_to_rgb(h, s, l), bg) < ratio && (0.0..=1.0).contains(&(l + step)) {
        l += step;
    }
    hsl_to_rgb(h, s, l)
}

/// The legible text variant of an accent fill on `bg` (4.5:1, §1.1).
pub fn legible(color: u32, bg: u32) -> u32 {
    reach(color, bg, 4.5)
}

/// The typed `theme.json` document (`schemas/theme.schema.json`). Every key is
/// optional in the file; a missing key takes its default. Kept local:
/// `jisuno-logic` has no theme module yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeJson {
    pub name: String,
    pub appearance: String,
    pub accent_dictate: String,
    pub show_latency: bool,
}

impl Default for ThemeJson {
    fn default() -> Self {
        Self {
            name: "jisuno-dark".into(),
            appearance: "system".into(),
            accent_dictate: "#8b5cf6".into(),
            show_latency: false,
        }
    }
}

impl ThemeJson {
    /// Parse `theme.json`: unknown keys are errors, bad values are errors. `accent_command` and `hud.style`, which older versions wrote,
    /// are ignored: an existing file must not stop working.
    pub fn parse(text: &str) -> Result<Self> {
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|e| anyhow!("invalid JSON: {e}"))?;
        let obj = value
            .as_object()
            .ok_or_else(|| anyhow!("theme: expected an object"))?;
        for key in obj.keys() {
            if !matches!(
                key.as_str(),
                "$schema" | "name" | "appearance" | "accent_dictate" | "accent_command" | "hud"
            ) {
                return Err(anyhow!("theme: unknown key {key:?}"));
            }
        }
        let mut out = Self::default();
        let get_str = |key: &str| -> Result<Option<String>> {
            match obj.get(key) {
                None => Ok(None),
                Some(v) => Ok(Some(
                    v.as_str()
                        .ok_or_else(|| anyhow!("theme: {key:?} must be a string"))?
                        .to_string(),
                )),
            }
        };
        if let Some(name) = get_str("name")? {
            if !matches!(name.as_str(), "jisuno-light" | "jisuno-dark") {
                return Err(anyhow!("theme: name must be jisuno-light or jisuno-dark"));
            }
            out.name = name;
        }
        if let Some(appearance) = get_str("appearance")? {
            if !matches!(appearance.as_str(), "system" | "fixed") {
                return Err(anyhow!("theme: appearance must be system or fixed"));
            }
            out.appearance = appearance;
        }
        if let Some(accent) = get_str("accent_dictate")? {
            if !accent.starts_with('#')
                || parse_hex(&accent).is_none()
                || accent != accent.to_lowercase()
            {
                return Err(anyhow!(
                    "theme: \"accent_dictate\" must be #rrggbb (lowercase)"
                ));
            }
            out.accent_dictate = accent;
        }
        if let Some(hud) = obj.get("hud") {
            let hud = hud
                .as_object()
                .ok_or_else(|| anyhow!("theme: \"hud\" must be an object"))?;
            for key in hud.keys() {
                if !matches!(key.as_str(), "style" | "show_latency") {
                    return Err(anyhow!("theme: unknown hud key {key:?}"));
                }
            }
            if let Some(show) = hud.get("show_latency") {
                out.show_latency = show
                    .as_bool()
                    .ok_or_else(|| anyhow!("theme: hud.show_latency must be a boolean"))?;
            }
        }
        Ok(out)
    }
}

/// The resolved theme: a Quiet palette plus the accent fills and their
/// legible text variants. A custom `accent_dictate` keeps its fill; the text
/// variant is derived by the legibility rule (§1.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Theme {
    pub palette: Palette,
    pub dark: bool,
    pub dictate_fill: u32,
    pub dictate_text: u32,
}

impl Theme {
    pub fn quiet_light() -> Self {
        Self {
            palette: QUIET_LIGHT,
            dark: false,
            dictate_fill: DICTATE_FILL,
            dictate_text: DICTATE_TEXT_LIGHT,
        }
    }

    pub fn quiet_dark() -> Self {
        Self {
            palette: QUIET_DARK,
            dark: true,
            dictate_fill: DICTATE_FILL,
            dictate_text: DICTATE_TEXT_DARK,
        }
    }

    /// The look `theme.json` asks for (§1.1, §12): `fixed` uses the palette
    /// `name`, `system` follows the system's appearance. The accent is taken
    /// as written; a custom one derives its text for legibility.
    pub fn from_json(doc: &ThemeJson, system_dark: bool) -> Self {
        let dark = match doc.appearance.as_str() {
            "fixed" => doc.name == "jisuno-dark",
            _ => system_dark,
        };
        let mut theme = if dark {
            Self::quiet_dark()
        } else {
            Self::quiet_light()
        };
        if doc.accent_dictate != ThemeJson::default().accent_dictate {
            if let Some(fill) = parse_hex(&doc.accent_dictate) {
                theme.dictate_fill = fill;
                theme.dictate_text = legible(fill, theme.palette.bg);
            }
        }
        theme
    }
}

/// Countdown meta from the ms left: `0:15 left` down to `0:00 left` (§3.3 H5).
/// Rounds up, as the prototype does, so the first tick still reads `0:15 left`.
pub fn format_countdown(ms_left: u64) -> String {
    let secs = ms_left.div_ceil(1000);
    format!("{}:{:02} left", secs / 60, secs % 60)
}

/// Settings, panel and Setup components (cards, rows, controls). Sizes only.
pub const CARD_RADIUS: f32 = 12.0;
pub const CARD_ROW_PAD_X: f32 = 16.0;
pub const CARD_ROW_PAD_Y: f32 = 11.0;
pub const CARD_ROW_MIN_H: f32 = 48.0;
pub const SIDEBAR_ITEM_H: f32 = 32.0;
pub const SIDEBAR_MARK: f32 = 28.0;
pub const TOGGLE_W: f32 = 36.0;
pub const TOGGLE_H: f32 = 20.0;
pub const BADGE_H: f32 = 20.0;
pub const SECTION_GAP: f32 = 20.0;
pub const POPOVER_MARK: f32 = 30.0;
/// Settings window per `spec-ui.md` B: 860 x 580, sidebar 208, 28 pt padding.
pub const SETTINGS_WINDOW_W: f32 = 860.0;
pub const SETTINGS_WINDOW_H: f32 = 580.0;
/// The smallest Settings window: the sidebar plus a usable pane.
pub const SETTINGS_MIN_W: f32 = 640.0;
pub const SETTINGS_MIN_H: f32 = 420.0;
pub const SETTINGS_NAV_W: f32 = 208.0;
pub const SETTINGS_BODY_PAD: f32 = 28.0;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palettes_match_the_spec_table() {
        assert_eq!(QUIET_LIGHT.bg, 0xffffff);
        assert_eq!(QUIET_LIGHT.ground, 0xf3f1f9);
        assert_eq!(QUIET_LIGHT.text, 0x1c1a26);
        assert_eq!(QUIET_LIGHT.soft, 0x625d73);
        assert_eq!(QUIET_DARK.bg, 0x15131f);
        assert_eq!(QUIET_DARK.ground, 0x0f0d18);
        assert_eq!(QUIET_DARK.text, 0xece9f5);
        assert_eq!(HUD_TOKENS.bg, 0x141122);
        assert_eq!(HUD_TOKENS.dictate, 0xa78bfa);
        assert_eq!(DICTATE_FILL, 0x8b5cf6);
    }

    #[test]
    fn body_text_stays_legible() {
        for p in [QUIET_LIGHT, QUIET_DARK] {
            assert!(contrast(p.text, p.bg) >= 7.0);
            assert!(contrast(p.soft, p.bg) >= 4.5, "soft {:06x}", p.soft);
            assert!(contrast(p.soft, p.panel) >= 4.5);
        }
        for c in [
            HUD_TOKENS.text,
            HUD_TOKENS.soft,
            HUD_TOKENS.dictate,
            HUD_TOKENS.ok,
            HUD_TOKENS.err,
            HUD_TOKENS.unsure,
        ] {
            assert!(contrast(c, HUD_TOKENS.bg) >= 4.5, "hud {c:06x}");
        }
    }

    #[test]
    fn spec_accents_stay_legible() {
        for (text, bg) in [
            (DICTATE_TEXT_LIGHT, QUIET_LIGHT.bg),
            (DICTATE_TEXT_DARK, QUIET_DARK.bg),
            (0xffffff, BUTTON_FILL),
            (HUD_TOKENS.on_light, HUD_TOKENS.text),
        ] {
            assert!(contrast(text, bg) >= 4.5, "{text:06x} on {bg:06x}");
        }
    }

    #[test]
    fn derived_text_matches_the_spec_accents() {
        // The derivation recovers the spec's hand-worked text variants closely:
        // same hue family and legible; the table values stay the stored tokens.
        for ((fill, bg, spec), name) in [
            (
                (DICTATE_FILL, QUIET_LIGHT.bg, DICTATE_TEXT_LIGHT),
                "dictate light",
            ),
            (
                (DICTATE_FILL, QUIET_DARK.bg, DICTATE_TEXT_DARK),
                "dictate dark",
            ),
        ] {
            let derived = legible(fill, bg);
            assert!(contrast(derived, bg) >= 4.5, "{name}");
            let (dh, ds, _) = rgb_to_hsl(derived);
            let (sh, ss, _) = rgb_to_hsl(spec);
            let hue_gap = (dh - sh).abs().min(1.0 - (dh - sh).abs());
            assert!(
                hue_gap < 0.06 && (ds - ss).abs() < 0.35,
                "{name}: {derived:06x}"
            );
        }
    }

    #[test]
    fn theme_json_defaults_follow_the_system_appearance() {
        let doc = ThemeJson::parse("{}").unwrap();
        assert_eq!(Theme::from_json(&doc, false), Theme::quiet_light());
        assert_eq!(Theme::from_json(&doc, true), Theme::quiet_dark());
    }

    #[test]
    fn a_fixed_theme_ignores_the_system() {
        let doc = ThemeJson::parse(r#"{"name": "jisuno-dark", "appearance": "fixed"}"#).unwrap();
        assert_eq!(Theme::from_json(&doc, false), Theme::quiet_dark());
    }

    #[test]
    fn theme_json_applies_accent_overrides_legibly() {
        let doc = ThemeJson::parse(r##"{"accent_dictate": "#00aa00"}"##).unwrap();
        let theme = Theme::from_json(&doc, false);
        assert_eq!(theme.dictate_fill, 0x00aa00);
        assert!(contrast(theme.dictate_text, theme.palette.bg) >= 4.5);
    }

    #[test]
    fn theme_json_rejects_bad_values() {
        for value in [
            serde_json::json!({"nope": 1}),
            serde_json::json!({"name": "solarized"}),
            serde_json::json!({"accent_dictate": "red"}),
            serde_json::json!({"accent_dictate": "#3A85F7"}),
            serde_json::json!({"hud": {"nope": 1}}),
            serde_json::json!({"hud": {"show_latency": "yes"}}),
        ] {
            assert!(ThemeJson::parse(&value.to_string()).is_err(), "{value}");
        }
    }

    #[test]
    fn countdown_formats_like_the_prototype() {
        assert_eq!(format_countdown(15_000), "0:15 left");
        assert_eq!(format_countdown(14_001), "0:15 left");
        assert_eq!(format_countdown(14_000), "0:14 left");
        assert_eq!(format_countdown(1), "0:01 left");
        assert_eq!(format_countdown(0), "0:00 left");
        assert_eq!(format_countdown(60_000), "1:00 left");
    }

    /// Settings used to write these keys into every theme.json.
    #[test]
    fn theme_json_ignores_keys_of_older_versions() {
        let old = serde_json::json!({
            "accent_dictate": "#00aa00",
            "accent_command": "#06b6d4",
            "hud": {"style": "island", "show_latency": true},
        });
        let theme = ThemeJson::parse(&old.to_string()).unwrap();
        assert_eq!(theme.accent_dictate, "#00aa00");
        assert!(theme.show_latency);
    }
}
