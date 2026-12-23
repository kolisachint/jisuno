//! The Jisuno line icons and the wave mark. One set, drawn on a 16 x 16 grid
//! with round ends, so the same shape reads the same in the panel, Setup and
//! Settings on macOS and Linux. GPUI tints them with the text colour.

use std::time::Duration;

use gpui::{prelude::*, rgb, svg, Svg, TimedTransformation, Transformation};

use crate::tokens::{u, SPIN_MS};

/// One icon of the set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    /// The Jisuno mark: five bars of a sound wave.
    Mark,
    General,
    Microphone,
    Model,
    Keys,
    Access,
    Appearance,
    File,
    Check,
    Alert,
    Close,
    Chevron,
    ChevronDown,
    Copy,
    Search,
}

/// Wrap paths in the shared 16 x 16 frame at a stroke width.
macro_rules! frame {
    ($width:literal, $paths:literal) => {
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64" viewBox="0 0 16 16" fill="none" stroke="#000" stroke-linecap="round" stroke-linejoin="round" stroke-width=""##,
            $width,
            r##"">"##,
            $paths,
            "</svg>"
        )
    };
}

impl Icon {
    fn source(self) -> &'static str {
        match self {
            Icon::Mark => frame!(
                "1.8",
                r##"<path d="M2 6.5v3M5 4v8M8 2v12M11 4.5v7M14 6.5v3"/>"##
            ),
            // The sliders' lines stop at the knobs: an icon is one colour, so
            // nothing can cover a line.
            Icon::General => frame!(
                "1.4",
                r##"<path d="M2.5 4.5h1.9M7.6 4.5h5.9M2.5 8h6.4M12.1 8h1.4M2.5 11.5h.9M6.6 11.5h6.9"/><circle cx="6" cy="4.5" r="1.6"/><circle cx="10.5" cy="8" r="1.6"/><circle cx="5" cy="11.5" r="1.6"/>"##
            ),
            Icon::Microphone => frame!(
                "1.4",
                r##"<rect x="6" y="2" width="4" height="7.5" rx="2"/><path d="M3.8 7.6a4.2 4.2 0 0 0 8.4 0M8 11.8V14"/>"##
            ),
            Icon::Model => frame!(
                "1.4",
                r##"<rect x="4" y="4" width="8" height="8" rx="1.6"/><path d="M6.3 2v2M9.7 2v2M6.3 12v2M9.7 12v2M2 6.3h2M2 9.7h2M12 6.3h2M12 9.7h2"/>"##
            ),
            Icon::Keys => frame!(
                "1.4",
                r##"<rect x="1.8" y="4" width="12.4" height="8" rx="1.6"/><path d="M5 9.6h6M4.6 6.6h.01M7 6.6h.01M9.2 6.6h.01M11.4 6.6h.01"/>"##
            ),
            Icon::Access => frame!(
                "1.4",
                r##"<path d="M8 1.9l5 1.9v3.9c0 3.1-2.1 5.4-5 6.4-2.9-1-5-3.3-5-6.4V3.8z"/><path d="M5.8 8l1.6 1.6 2.9-3.1"/>"##
            ),
            Icon::Appearance => frame!(
                "1.4",
                r##"<circle cx="8" cy="8" r="5.6"/><path d="M8 2.4a5.6 5.6 0 0 1 0 11.2z" fill="#000"/>"##
            ),
            Icon::File => frame!(
                "1.4",
                r##"<path d="M4 1.8h5.2l3 3V14.2H4z"/><path d="M9 1.8v3.2h3.2"/>"##
            ),
            Icon::Check => frame!("2", r##"<path d="M3.5 8.4l2.9 2.8 6-6.4"/>"##),
            Icon::Alert => frame!("2", r##"<path d="M8 3.4v5.4M8 12.2v.1"/>"##),
            Icon::Close => frame!("2", r##"<path d="M4.2 4.2l7.6 7.6M11.8 4.2l-7.6 7.6"/>"##),
            Icon::Chevron => frame!("1.4", r##"<path d="M6 3.8L10.2 8 6 12.2"/>"##),
            Icon::ChevronDown => frame!("1.4", r##"<path d="M3.8 6L8 10.2 12.2 6"/>"##),
            Icon::Search => frame!(
                "1.4",
                r##"<circle cx="7" cy="7" r="4.4"/><path d="M10.4 10.4l3.2 3.2"/>"##
            ),
            Icon::Copy => frame!(
                "1.4",
                r##"<rect x="5.5" y="5.5" width="8" height="8" rx="1.6"/><path d="M10.5 3.5v-.2A1.3 1.3 0 0 0 9.2 2H3.3A1.3 1.3 0 0 0 2 3.3v5.9a1.3 1.3 0 0 0 1.3 1.3h.2"/>"##
            ),
        }
    }
}

/// `icon` at `size` px (scales with the window's zoom), in `colour`.
pub fn icon(icon: Icon, size: f32, colour: u32) -> Svg {
    svg()
        .data(icon.source().as_bytes())
        .size(u(size))
        .flex_none()
        .text_color(rgb(colour))
}

/// The turning quarter arc of a working ring, `size` px across.
pub fn spinner(size: f32, colour: u32) -> Svg {
    svg()
        .data(
            br##"<svg xmlns="http://www.w3.org/2000/svg" width="144" height="144" viewBox="0 0 36 36" fill="none" stroke="#000" stroke-width="2" stroke-linecap="round"><path d="M18 1a17 17 0 0 1 17 17"/></svg>"##,
        )
        .size(u(size))
        .flex_none()
        .text_color(rgb(colour))
        .with_timed_transformation(TimedTransformation::rotation(
            Duration::from_millis(SPIN_MS),
            Transformation::default(),
        ))
}
