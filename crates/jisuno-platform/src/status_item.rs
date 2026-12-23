//! The bar item: Jisuno's icon in the macOS menu bar, and the same state for
//! the Omarchy bar.
//!
//! GPUI owns the run loop but has no status-item API, so the `NSStatusItem` is
//! created beside it with objc2 on the main thread. Clicks and menu rows travel
//! back to the app over a channel that the tick drains.
//!
//! The app hands over one [`BarView`] per tick; [`StatusItem::update`] repaints
//! only what changed. The icon is the five-bar wave that stands for Jisuno
//! everywhere, always the same width (`docs/design/app-ui.md` §2):
//!
//! | Icon | State |
//! |---|---|
//! | wave | ready |
//! | pale wave | the model is not in memory |
//! | wave in a violet circle | listening |
//! | turning ring | working, or loading the model |
//! | orange dot | something needs the user |
//! | red dot | the key is paused by a password field |
//!
//! Linux has no tray: [`StatusItem`] writes the same view to `status.json`
//! through `linux_status`, which the Omarchy bar item reads.

use std::sync::mpsc;

/// An action from the bar item. Sent to the app thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    /// The icon was left-clicked: open the panel, or close it.
    TogglePanel,
    /// `Open Jisuno` or `Fix permissions…` in the menu.
    OpenPanel,
    WarmModel,
    UnloadModel,
    OpenSettings,
    Quit,
}

/// What the icon shows. One state at a time; the dots are separate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IconState {
    Ready,
    #[default]
    NotLoaded,
    Listening,
    /// Decoding, or loading the model.
    Working,
}

/// Something only the user can fix, with the one button that fixes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarNeed {
    pub title: String,
    pub text: String,
    pub button: String,
    /// The button's name for `jisuno ctl fix`.
    pub fix: String,
}

/// Everything the bar item, its tooltip and its menu show.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BarView {
    pub icon: IconState,
    pub need: Option<BarNeed>,
    /// A password field has the keyboard (macOS Secure Input).
    pub key_paused: bool,
    /// `Ready`, `Needs you`, `Downloading 42%`.
    pub headline: String,
    /// One line on the model: `Nemotron is in memory`.
    pub detail: String,
    /// The model's short name: `Nemotron`.
    pub model: String,
    /// The dictation key as people read it: `Right Alt`.
    pub key: String,
    pub model_loaded: bool,
    pub model_present: bool,
}

impl BarView {
    /// Tooltip and VoiceOver label.
    pub fn label(&self) -> String {
        let state = if self.need.is_some() {
            "needs you"
        } else if self.key_paused {
            "key paused"
        } else {
            match self.icon {
                IconState::Ready => "ready",
                IconState::NotLoaded => "ready, loads on first use",
                IconState::Listening => "listening",
                IconState::Working => "working",
            }
        };
        format!("Jisuno, {state}")
    }

    /// The menu's first row: `Ready · Nemotron`.
    pub fn menu_title(&self) -> String {
        format!("{} · {}", self.headline, self.model)
    }

    /// The menu's model row.
    pub fn model_row(&self) -> &'static str {
        if self.model_loaded {
            "Unload model"
        } else {
            "Load model now"
        }
    }
}

/// `0xRRGGBB` of the violet circle (`dark` menu bar or not).
pub fn listening_hex(dark: bool) -> u32 {
    if dark {
        0xa7_8b_fa
    } else {
        0x7c_3a_ed
    }
}

/// `0xRRGGBB` of the turning ring.
pub fn working_hex(dark: bool) -> u32 {
    if dark {
        0x60_a5_fa
    } else {
        0x25_63_eb
    }
}

/// The dot at the bottom right, `None` when nothing is wrong. A need wins
/// over the paused key: it is the one with a button.
pub fn dot_hex(view: &BarView) -> Option<u32> {
    if view.need.is_some() {
        Some(0xf5_9e_0b)
    } else if view.key_paused {
        Some(0xdc_26_26)
    } else {
        None
    }
}

/// Opacity of the wave: pale while it cannot dictate at once.
pub fn wave_alpha(view: &BarView) -> f64 {
    if view.icon == IconState::Ready && view.need.is_none() {
        1.0
    } else {
        0.6
    }
}

/// The running bar item. Main-thread only; the app owns it for its whole
/// lifetime. Dropping removes the item from the bar.
pub struct StatusItem {
    #[cfg(target_os = "macos")]
    inner: macos_impl::Inner,
    /// Kept alive so the app's receiver does not see a disconnect.
    #[cfg(not(target_os = "macos"))]
    _sender: mpsc::Sender<MenuAction>,
    shown: std::cell::RefCell<Option<BarView>>,
}

impl StatusItem {
    /// Create the item and its menu, and wire `sender` to both. Must run on
    /// the main thread. Linux only starts reporting to `status.json`.
    pub fn new(sender: mpsc::Sender<MenuAction>) -> anyhow::Result<Self> {
        Ok(Self {
            #[cfg(target_os = "macos")]
            inner: macos_impl::create(sender)?,
            #[cfg(not(target_os = "macos"))]
            _sender: sender,
            shown: std::cell::RefCell::new(None),
        })
    }

    /// Show `view`. Cheap to call every tick: nothing happens until the view
    /// changes, except the ring, which turns.
    pub fn update(&self, view: &BarView) {
        if self.shown.borrow().as_ref() == Some(view) {
            #[cfg(target_os = "macos")]
            self.inner.turn_ring(view);
            return;
        }
        #[cfg(target_os = "macos")]
        self.inner.show(view);
        #[cfg(target_os = "linux")]
        crate::linux_status::publish(view);
        *self.shown.borrow_mut() = Some(view.clone());
    }

    /// Screen frame of the icon `(x, y, w, h)`, to open the panel under it.
    /// `None` where the bar does not say (Linux).
    pub fn button_frame(&self) -> Option<(f64, f64, f64, f64)> {
        #[cfg(target_os = "macos")]
        {
            self.inner.button_frame()
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }
}

#[cfg(target_os = "linux")]
impl Drop for StatusItem {
    fn drop(&mut self) {
        crate::linux_status::clear();
    }
}

#[cfg(target_os = "macos")]
mod macos_impl {
    use std::cell::Cell;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, NSObject};
    use objc2::{define_class, sel, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{
        NSAccessibility, NSAppearanceCustomization, NSApplication, NSBezierPath, NSColor,
        NSEventMask, NSEventModifierFlags, NSEventType, NSImage, NSLineCapStyle, NSMenu,
        NSMenuItem, NSStatusBar, NSStatusBarButton, NSStatusItem, NSView,
    };
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

    use super::*;

    /// Menu rows, by the tag AppKit hands back.
    const ROW_STATUS: isize = 1;
    const ROW_OPEN: isize = 2;
    const ROW_MODEL: isize = 3;
    const ROW_FIX: isize = 4;
    const ROW_SETTINGS: isize = 5;
    const ROW_QUIT: isize = 6;

    struct TargetIvars {
        sender: Mutex<mpsc::Sender<MenuAction>>,
        /// The right-click menu. Set once in `create`.
        menu: Mutex<Option<Retained<NSMenu>>>,
        /// What the model row does now: unload when loaded, else load.
        model_loaded: Cell<bool>,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "JisunoMenuTarget"]
        #[ivars = TargetIvars]
        struct MenuTarget;

        impl MenuTarget {
            #[unsafe(method(jisunoMenuAction:))]
            fn on_action(&self, item: Option<&NSMenuItem>) {
                let action = match item.map(|i| i.tag()) {
                    Some(ROW_OPEN | ROW_FIX) => MenuAction::OpenPanel,
                    Some(ROW_MODEL) if self.ivars().model_loaded.get() => MenuAction::UnloadModel,
                    Some(ROW_MODEL) => MenuAction::WarmModel,
                    Some(ROW_SETTINGS) => MenuAction::OpenSettings,
                    Some(ROW_QUIT) => MenuAction::Quit,
                    _ => return,
                };
                self.send(action);
            }

            /// Left-click toggles the panel, right-click opens the menu.
            #[unsafe(method(jisunoClick:))]
            fn on_click(&self, button: Option<&NSStatusBarButton>) {
                let right = MainThreadMarker::new()
                    .and_then(|mtm| NSApplication::sharedApplication(mtm).currentEvent())
                    .map(|event| event.r#type() == NSEventType::RightMouseUp)
                    .unwrap_or(false);
                if right {
                    self.pop_menu(button);
                } else {
                    self.send(MenuAction::TogglePanel);
                }
            }
        }
    );

    impl MenuTarget {
        fn new(sender: mpsc::Sender<MenuAction>, mtm: MainThreadMarker) -> Retained<Self> {
            let this = mtm.alloc::<Self>();
            let this = this.set_ivars(TargetIvars {
                sender: Mutex::new(sender),
                menu: Mutex::new(None),
                model_loaded: Cell::new(false),
            });
            unsafe { objc2::msg_send![super(this), init] }
        }

        fn as_object(&self) -> &AnyObject {
            self.as_super().as_super()
        }

        fn send(&self, action: MenuAction) {
            let sender = self
                .ivars()
                .sender
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let _ = sender.send(action);
        }

        fn pop_menu(&self, button: Option<&NSStatusBarButton>) {
            let menu = self
                .ivars()
                .menu
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone();
            let (Some(button), Some(menu)) = (button, menu) else {
                return;
            };
            let view: &NSView = button.as_super().as_super().as_super();
            let height = view.bounds().size.height;
            menu.popUpMenuPositioningItem_atLocation_inView(
                None,
                NSPoint { x: 0.0, y: height },
                Some(view),
            );
        }
    }

    /// The icon's canvas, pt. The same for every state, so the item never
    /// moves its neighbours.
    const CANVAS: NSSize = NSSize {
        width: 20.0,
        height: 18.0,
    };
    const CENTER: NSPoint = NSPoint { x: 10.0, y: 9.0 };

    /// The mark's five bars on its 16 x 16 grid: `(x, bottom, top)`.
    const BARS: [(f64, f64, f64); 5] = [
        (2.0, 6.5, 9.5),
        (5.0, 4.0, 12.0),
        (8.0, 2.0, 14.0),
        (11.0, 4.5, 11.5),
        (14.0, 6.5, 9.5),
    ];

    /// The ring turns once per second, in steps of this length.
    const RING_STEP: Duration = Duration::from_millis(60);
    const RING_DEGREES: f64 = 360.0 * 0.060;

    fn rgb(hex: u32) -> Retained<NSColor> {
        let channel = |shift: u32| f64::from((hex >> shift) & 0xff) / 255.0;
        NSColor::colorWithSRGBRed_green_blue_alpha(channel(16), channel(8), channel(0), 1.0)
    }

    /// Dark menu bar: the appearance name carries `Dark`.
    fn is_dark(button: &NSStatusBarButton) -> bool {
        button
            .effectiveAppearance()
            .name()
            .to_string()
            .contains("Dark")
    }

    /// Stroke the wave at `size` pt around the canvas centre in the current colour.
    fn stroke_wave(size: f64, width: f64) {
        let scale = size / 16.0;
        let at = |x: f64, y: f64| {
            NSPoint::new(CENTER.x + (x - 8.0) * scale, CENTER.y + (y - 8.0) * scale)
        };
        let path = NSBezierPath::bezierPath();
        for (x, bottom, top) in BARS {
            path.moveToPoint(at(x, bottom));
            path.lineToPoint(at(x, top));
        }
        path.setLineWidth(width);
        path.setLineCapStyle(NSLineCapStyle::Round);
        path.stroke();
    }

    fn circle(center: NSPoint, radius: f64) -> Retained<NSBezierPath> {
        NSBezierPath::bezierPathWithOvalInRect(NSRect::new(
            NSPoint::new(center.x - radius, center.y - radius),
            NSSize::new(radius * 2.0, radius * 2.0),
        ))
    }

    fn stroke_ring(dark: bool, angle: f64) {
        let colour = rgb(working_hex(dark));
        colour.colorWithAlphaComponent(0.3).setStroke();
        let track = circle(CENTER, 7.0);
        track.setLineWidth(2.0);
        track.stroke();
        colour.setStroke();
        let arc = NSBezierPath::bezierPath();
        arc.appendBezierPathWithArcWithCenter_radius_startAngle_endAngle_clockwise(
            CENTER,
            7.0,
            90.0 - angle,
            -angle,
            true,
        );
        arc.setLineWidth(2.0);
        arc.setLineCapStyle(NSLineCapStyle::Round);
        arc.stroke();
    }

    /// The icon for `view`, with the ring at `angle` degrees. A plain wave
    /// stays a template image, so macOS tints it like its own icons.
    fn icon(view: &BarView, dark: bool, angle: f64) -> Retained<NSImage> {
        let state = view.icon;
        let dot = dot_hex(view);
        let template = dot.is_none() && matches!(state, IconState::Ready | IconState::NotLoaded);
        let alpha = wave_alpha(view);
        let handler = block2::RcBlock::new(move |_: NSRect| -> objc2::runtime::Bool {
            match state {
                IconState::Listening => {
                    rgb(listening_hex(dark)).setFill();
                    circle(CENTER, 9.0).fill();
                    rgb(if dark { 0x1b_16_30 } else { 0xff_ff_ff }).setStroke();
                    stroke_wave(11.0, 1.4);
                }
                IconState::Working => stroke_ring(dark, angle),
                IconState::Ready | IconState::NotLoaded => {
                    let ink = if template {
                        NSColor::blackColor()
                    } else {
                        NSColor::labelColor()
                    };
                    ink.colorWithAlphaComponent(alpha).setStroke();
                    stroke_wave(16.0, 1.6);
                }
            }
            if let Some(hex) = dot {
                rgb(hex).setFill();
                circle(NSPoint::new(16.5, 3.5), 3.5).fill();
            }
            objc2::runtime::Bool::YES
        });
        let image = NSImage::imageWithSize_flipped_drawingHandler(CANVAS, false, &handler);
        image.setTemplate(template);
        image
    }

    pub(super) struct Inner {
        item: Retained<NSStatusItem>,
        target: Retained<MenuTarget>,
        menu: Retained<NSMenu>,
        ring_at: Cell<Instant>,
        ring_angle: Cell<f64>,
        mtm: MainThreadMarker,
    }

    impl Inner {
        pub(super) fn button_frame(&self) -> Option<(f64, f64, f64, f64)> {
            let button = self.item.button(self.mtm)?;
            let view: &NSView = button.as_super().as_super().as_super();
            let frame = view.window()?.frame();
            Some((
                frame.origin.x,
                frame.origin.y,
                frame.size.width,
                frame.size.height,
            ))
        }

        fn paint(&self, view: &BarView) {
            if let Some(button) = self.item.button(self.mtm) {
                let image = icon(view, is_dark(&button), self.ring_angle.get());
                button.setImage(Some(&image));
            }
        }

        pub(super) fn turn_ring(&self, view: &BarView) {
            if view.icon == IconState::Working && self.ring_at.get().elapsed() >= RING_STEP {
                self.ring_at.set(Instant::now());
                self.ring_angle
                    .set((self.ring_angle.get() + RING_DEGREES) % 360.0);
                self.paint(view);
            }
        }

        pub(super) fn show(&self, view: &BarView) {
            self.paint(view);
            if let Some(button) = self.item.button(self.mtm) {
                let label = NSString::from_str(&view.label());
                button.setToolTip(Some(&label));
                button.setAccessibilityLabel(Some(&label));
            }
            self.target.ivars().model_loaded.set(view.model_loaded);
            for row in self.menu.itemArray().iter() {
                match row.tag() {
                    ROW_STATUS => row.setTitle(&NSString::from_str(&view.menu_title())),
                    ROW_MODEL => {
                        row.setTitle(&NSString::from_str(view.model_row()));
                        row.setEnabled(view.model_loaded || view.model_present);
                    }
                    ROW_FIX => row.setHidden(view.need.is_none()),
                    _ => {}
                }
            }
        }
    }

    pub(super) fn create(sender: mpsc::Sender<MenuAction>) -> anyhow::Result<Inner> {
        let mtm = MainThreadMarker::new()
            .ok_or_else(|| anyhow::anyhow!("status item must be created on the main thread"))?;
        let target = MenuTarget::new(sender, mtm);

        let bar = NSStatusBar::systemStatusBar();
        let item = bar.statusItemWithLength(objc2_app_kit::NSVariableStatusItemLength);
        // A stable autosave name keeps the item where the user Cmd-drags it
        // across launches, and an item that was hidden (dragged out of the
        // bar) comes back on the next launch.
        item.setAutosaveName(Some(&NSString::from_str("jisuno.status")));
        item.setVisible(true);

        if let Some(button) = item.button(mtm) {
            // The menu is not the button's own, so a plain click reaches the
            // action instead of opening it.
            unsafe { button.setTarget(Some(target.as_object())) };
            unsafe { button.setAction(Some(sel!(jisunoClick:))) };
            button.sendActionOn(NSEventMask::LeftMouseUp | NSEventMask::RightMouseUp);
        }

        let menu = NSMenu::new(mtm);
        menu.setAutoenablesItems(false);
        let none = NSEventModifierFlags::empty();
        let chord = NSEventModifierFlags::Control | NSEventModifierFlags::Option;
        let add = |title: &str, tag: isize, key: &str, mods: NSEventModifierFlags| {
            // SAFETY: the target outlives the menu (both live in `Inner`) and
            // implements the selector.
            unsafe {
                let row = menu.addItemWithTitle_action_keyEquivalent(
                    &NSString::from_str(title),
                    Some(sel!(jisunoMenuAction:)),
                    &NSString::from_str(key),
                );
                row.setTag(tag);
                row.setKeyEquivalentModifierMask(mods);
                row.setTarget(Some(target.as_object()));
                row
            }
        };
        add("Jisuno", ROW_STATUS, "", none).setEnabled(false);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add("Open Jisuno", ROW_OPEN, "", none);
        add("Load model now", ROW_MODEL, "w", chord);
        add("Fix permissions…", ROW_FIX, "", none);
        add("Settings…", ROW_SETTINGS, ",", chord);
        menu.addItem(&NSMenuItem::separatorItem(mtm));
        add("Quit Jisuno", ROW_QUIT, "q", NSEventModifierFlags::Command);
        *target
            .ivars()
            .menu
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(menu.clone());

        let inner = Inner {
            item,
            target,
            menu,
            ring_at: Cell::new(Instant::now()),
            ring_angle: Cell::new(0.0),
            mtm,
        };
        inner.show(&BarView::default());
        Ok(inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view(icon: IconState) -> BarView {
        BarView {
            icon,
            headline: "Ready".into(),
            model: "Nemotron".into(),
            model_loaded: true,
            ..BarView::default()
        }
    }

    fn need() -> Option<BarNeed> {
        Some(BarNeed {
            title: "Accessibility is off for Jisuno".into(),
            text: String::new(),
            button: "Turn on".into(),
            fix: "accessibility".into(),
        })
    }

    #[test]
    fn labels_say_one_thing() {
        let mut view = view(IconState::Ready);
        assert_eq!(view.label(), "Jisuno, ready");
        view.key_paused = true;
        assert_eq!(view.label(), "Jisuno, key paused");
        view.need = need();
        assert_eq!(view.label(), "Jisuno, needs you");
        assert_eq!(
            self::view(IconState::NotLoaded).label(),
            "Jisuno, ready, loads on first use"
        );
        assert_eq!(
            self::view(IconState::Listening).label(),
            "Jisuno, listening"
        );
        assert_eq!(self::view(IconState::Working).label(), "Jisuno, working");
    }

    #[test]
    fn a_need_shows_an_orange_dot_and_a_pale_wave() {
        let mut view = view(IconState::Ready);
        assert_eq!((dot_hex(&view), wave_alpha(&view)), (None, 1.0));
        view.key_paused = true;
        assert_eq!(dot_hex(&view), Some(0xdc2626));
        view.need = need();
        assert_eq!((dot_hex(&view), wave_alpha(&view)), (Some(0xf59e0b), 0.6));
        assert_eq!(wave_alpha(&self::view(IconState::NotLoaded)), 0.6);
    }

    #[test]
    fn the_model_row_follows_the_model() {
        let mut view = view(IconState::Ready);
        assert_eq!(view.menu_title(), "Ready · Nemotron");
        assert_eq!(view.model_row(), "Unload model");
        view.model_loaded = false;
        assert_eq!(view.model_row(), "Load model now");
    }
}
