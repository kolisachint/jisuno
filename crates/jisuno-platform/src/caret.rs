//! Where the text caret of the focused app is, for the `hud: caret` overlay.
//!
//! macOS asks Accessibility for the focused element's selected range and its
//! bounds (`AXBoundsForRange`). AX reports global points with the origin at
//! the top-left of the primary display, y down: the GPUI global space the
//! HUD uses, so no conversion is needed. Apps that expose no text range (some
//! web views, terminals, games) give `None`, and the HUD falls back to the
//! notch. Linux has no caret query; it always answers `None`.

/// A rectangle in GPUI global points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Tallest rectangle still taken as a caret or a line of text. Anything
/// larger is a whole text area (an editor's frame) and says nothing about
/// where the typing is.
pub const MAX_CARET_HEIGHT: f64 = 120.0;

/// Whether `rect` looks like a caret: finite, a sane height, and not the
/// all-zero rectangle some apps return for "unknown".
pub fn plausible_caret(rect: Rect) -> bool {
    let finite = rect.x.is_finite()
        && rect.y.is_finite()
        && rect.width.is_finite()
        && rect.height.is_finite();
    let zero = rect.x == 0.0 && rect.y == 0.0 && rect.width == 0.0 && rect.height == 0.0;
    finite && !zero && rect.width >= 0.0 && rect.height > 0.0 && rect.height <= MAX_CARET_HEIGHT
}

/// The caret of the focused text element, or `None` when it cannot be read
/// (no Accessibility access, no focused text, or an app that does not say).
/// Bounded by a short Accessibility timeout, so it is safe on the main thread.
pub fn caret_rect() -> Option<Rect> {
    #[cfg(target_os = "macos")]
    {
        macos::caret_rect().filter(|rect| plausible_caret(*rect))
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::c_void;

    use super::Rect;

    const AX_OK: i32 = 0;
    const AX_CGRECT: u32 = 3; // kAXValueCGRectType
    const AX_CFRANGE: u32 = 4; // kAXValueCFRangeType
    const UTF8: u32 = 0x0800_0100; // kCFStringEncodingUTF8
    /// Seconds an AX call may block on the focused app before giving up.
    const AX_TIMEOUT_S: f32 = 0.08;

    #[repr(C)]
    #[derive(Clone, Copy, Default)]
    struct CfRange {
        location: isize,
        length: isize,
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXUIElementCreateSystemWide() -> *mut c_void;
        fn AXUIElementSetMessagingTimeout(element: *const c_void, seconds: f32) -> i32;
        fn AXUIElementCopyAttributeValue(
            element: *const c_void,
            attribute: *const c_void,
            value: *mut *const c_void,
        ) -> i32;
        fn AXUIElementCopyParameterizedAttributeValue(
            element: *const c_void,
            attribute: *const c_void,
            parameter: *const c_void,
            value: *mut *const c_void,
        ) -> i32;
        fn AXValueCreate(kind: u32, value: *const c_void) -> *mut c_void;
        fn AXValueGetValue(value: *const c_void, kind: u32, out: *mut c_void) -> bool;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithCString(
            alloc: *const c_void,
            s: *const i8,
            encoding: u32,
        ) -> *const c_void;
        fn CFRelease(value: *const c_void);
    }

    /// Owned CoreFoundation object; released on drop.
    struct Cf(*const c_void);

    impl Cf {
        fn take(ptr: *const c_void) -> Option<Self> {
            (!ptr.is_null()).then_some(Self(ptr))
        }
    }

    impl Drop for Cf {
        fn drop(&mut self) {
            // SAFETY: created by a Create/Copy call; exactly one release.
            unsafe { CFRelease(self.0) };
        }
    }

    fn cf_string(text: &str) -> Option<Cf> {
        let bytes = std::ffi::CString::new(text).ok()?;
        // SAFETY: NUL-terminated bytes, valid encoding constant.
        Cf::take(unsafe { CFStringCreateWithCString(std::ptr::null(), bytes.as_ptr(), UTF8) })
    }

    fn copy_attr(element: &Cf, attribute: &str) -> Option<Cf> {
        let name = cf_string(attribute)?;
        let mut out: *const c_void = std::ptr::null();
        // SAFETY: valid element and name; `out` receives a +1 reference.
        let code = unsafe { AXUIElementCopyAttributeValue(element.0, name.0, &mut out) };
        if code != AX_OK {
            return None;
        }
        Cf::take(out)
    }

    fn bounds_for(element: &Cf, range: CfRange) -> Option<Rect> {
        let name = cf_string("AXBoundsForRange")?;
        // SAFETY: `range` is a CFRange, matching the declared value kind.
        let param = Cf::take(unsafe {
            AXValueCreate(AX_CFRANGE, &range as *const CfRange as *const c_void)
        })?;
        let mut out: *const c_void = std::ptr::null();
        // SAFETY: valid element, name and parameter; `out` gets +1.
        let code = unsafe {
            AXUIElementCopyParameterizedAttributeValue(element.0, name.0, param.0, &mut out)
        };
        if code != AX_OK {
            return None;
        }
        let value = Cf::take(out)?;
        let mut rect = [0.0f64; 4];
        // SAFETY: a CGRect is four f64s (origin x, y, size w, h).
        let ok = unsafe { AXValueGetValue(value.0, AX_CGRECT, rect.as_mut_ptr() as *mut c_void) };
        ok.then_some(Rect {
            x: rect[0],
            y: rect[1],
            width: rect[2],
            height: rect[3],
        })
    }

    pub(super) fn caret_rect() -> Option<Rect> {
        // SAFETY: returns a +1 system-wide element.
        let system = Cf::take(unsafe { AXUIElementCreateSystemWide() })?;
        // SAFETY: valid element; a failure only keeps the default timeout.
        unsafe { AXUIElementSetMessagingTimeout(system.0, AX_TIMEOUT_S) };
        let focused = copy_attr(&system, "AXFocusedUIElement")?;
        // SAFETY: as above, for the focused element.
        unsafe { AXUIElementSetMessagingTimeout(focused.0, AX_TIMEOUT_S) };
        let range_value = copy_attr(&focused, "AXSelectedTextRange")?;
        let mut range = CfRange::default();
        // SAFETY: the attribute is documented as a CFRange AXValue.
        let ok = unsafe {
            AXValueGetValue(
                range_value.0,
                AX_CFRANGE,
                &mut range as *mut CfRange as *mut c_void,
            )
        };
        if !ok || range.location < 0 {
            return None;
        }
        // An empty selection is the caret itself. Some apps answer only for a
        // non-empty range: then measure the character before the caret.
        let caret = bounds_for(&focused, range).filter(|rect| super::plausible_caret(*rect));
        caret.or_else(|| {
            let before = CfRange {
                location: (range.location - 1).max(0),
                length: 1,
            };
            bounds_for(&focused, before).map(|rect| Rect {
                // The caret sits after that character.
                x: if range.location > 0 {
                    rect.x + rect.width
                } else {
                    rect.x
                },
                width: 0.0,
                ..rect
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn only_line_sized_rects_count_as_a_caret() {
        assert!(plausible_caret(rect(400.0, 300.0, 0.0, 18.0)));
        assert!(plausible_caret(rect(400.0, 300.0, 9.0, 18.0)));
        assert!(!plausible_caret(rect(0.0, 0.0, 0.0, 0.0)));
        assert!(!plausible_caret(rect(400.0, 300.0, 0.0, 0.0)));
        assert!(!plausible_caret(rect(0.0, 40.0, 1200.0, 800.0)));
        assert!(!plausible_caret(rect(f64::NAN, 300.0, 0.0, 18.0)));
        assert!(!plausible_caret(rect(400.0, 300.0, -3.0, 18.0)));
    }

    #[test]
    fn linux_and_tests_have_no_caret_query() {
        #[cfg(not(target_os = "macos"))]
        assert_eq!(caret_rect(), None);
    }
}
