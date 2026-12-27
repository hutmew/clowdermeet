//! What somebody does with the field, and what there is to see of it.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use clowdermeet_desktop::ui::secret::PasswordField;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    App, Bounds, Context, Focusable as _, Pixels, Point, Size, Window, point, px, size,
};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, NSObjectProtocol as _};
use objc2::{MainThreadMarker, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSTextField, NSTextInputContext,
    NSTextView, NSView,
};
use objc2_foundation::{NSDictionary, NSNumber, NSPoint, NSString};

use super::picture::{Behind, Picture};
use super::{Check, Kind, TYPED, pretend};

impl Check {
    pub async fn press(&mut self, key: Key, held: NSEventModifierFlags) {
        for kind in [NSEventType::KeyDown, NSEventType::KeyUp] {
            let text = match held.contains(SHIFT) && key.code == TAB.code {
                true => NSString::from_str("\u{19}"),
                false => NSString::from_str(key.text),
            };
            let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                kind,
                NSPoint::ZERO,
                held | key.flags,
                0.0,
                self.native.windowNumber(),
                None,
                &text,
                &text,
                false,
                key.code,
            )
            .expect("a valid key event");
            // The app offers these as a shortcut first.
            let is_shortcut = held.intersects(COMMAND | CONTROL) && kind == NSEventType::KeyDown;
            if !(is_shortcut && self.native.performKeyEquivalent(&event)) {
                self.native.sendEvent(&event);
            }
        }
        self.settle().await;
    }

    pub async fn type_text(&mut self) {
        for letter in TYPED.chars() {
            self.press(key(letter), NONE).await;
        }
    }

    /// Whatever is there goes, and `TYPED` stands there instead.
    pub async fn fill(&mut self) {
        self.empty().await;
        self.type_text().await;
        self.said();
    }

    pub async fn empty(&mut self) {
        self.on_password(|password, window, cx| password.clear(window, cx));
        self.settle().await;
        assert_eq!(self.text(), "");
        self.said();
    }

    pub async fn focus(&mut self) {
        self.on_password(|password, window, cx| password.focus(window, cx));
        self.settle().await;
        assert!(self.has_keys());
    }

    pub async fn elsewhere(&mut self) {
        let before = self.page.read_with(&self.cx, |page, _| page.before.clone());
        self.with_window(|window, cx| {
            before.update(cx, |input, cx| input.focus(window, cx));
        });
        self.settle().await;
        assert!(!self.has_keys());
    }

    pub async fn press_the_eye(&mut self) {
        self.with_window(|window, cx| window.click("password-eye", cx));
        self.settle().await;
        self.said();
    }

    pub fn click(&self, at: Point<Pixels>) {
        // AppKit follows the mouse until it is let go, so that has to be there already.
        let main_thread = MainThreadMarker::new().unwrap();
        let up = self.mouse(NSEventType::LeftMouseUp, at);
        NSApplication::sharedApplication(main_thread).postEvent_atStart(&up, false);
        self.native
            .sendEvent(&self.mouse(NSEventType::LeftMouseDown, at));
    }

    pub async fn scroll(&mut self, to: Pixels) {
        self.page.update(&mut self.cx, |page, cx| {
            page.scroll.set_offset(point(px(0.), -to));
            cx.notify();
        });
        self.settle().await;
    }

    pub async fn resize(&mut self, to: Size<Pixels>) {
        self.with_window(|window, _| window.resize(to));
        self.settle().await;
        self.settle().await;
        assert_eq!(self.with_window(|window, _| window.viewport_size()), to);
    }

    /// Lets everything happen that is on its way. A hidden window draws nothing by itself, and gpui leaves a frame out if
    /// it is asked too early. Three of them, because a stop for Tab passes the keyboard on after it was drawn, and
    /// AppKit hears of that with the next one.
    pub async fn settle(&mut self) {
        for _ in 0..3 {
            let is_drawn = Rc::new(Cell::new(false));
            let drawn = is_drawn.clone();
            self.with_window(|window, _| window.on_next_frame(move |_, _| drawn.set(true)));
            while !is_drawn.get() {
                self.pause().await;
                let nothing = std::ptr::null::<AnyObject>();
                // SAFETY: the signature of CALayerDelegate's method. gpui does not look at the layer.
                let _: () = unsafe { msg_send![&*self.canvas, displayLayer: nothing] };
            }
        }
        self.pause().await;
        assert!(!self.native.isVisible() && !pretend::wanted_the_screen());
        assert!(!pretend::would_have_beeped());
    }

    pub async fn pause(&self) {
        // AppKit ends what one Command+Z takes back when the next event comes, and here none comes by itself.
        let main_thread = MainThreadMarker::new().unwrap();
        let nothing = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
            NSEventType::ApplicationDefined,
            NSPoint::ZERO,
            NONE,
            0.0,
            0,
            None,
            0,
            0,
            0,
        )
        .expect("a valid event");
        NSApplication::sharedApplication(main_thread).postEvent_atStart(&nothing, false);
        let moment = Duration::from_millis(3);
        self.cx.background_executor().timer(moment).await;
    }

    pub fn with_window<T>(&mut self, act: impl FnOnce(&mut Window, &mut App) -> T) -> T {
        self.window
            .update(&mut self.cx, |_, window, cx| act(window, cx))
            .unwrap()
    }

    fn on_password(
        &mut self,
        act: impl FnOnce(&mut PasswordField, &mut Window, &mut Context<PasswordField>),
    ) {
        let password = self
            .page
            .read_with(&self.cx, |page, _| page.password.clone().unwrap());
        self.with_window(|window, cx| {
            password.update(cx, |password, cx| act(password, window, cx))
        });
    }

    pub fn said(&mut self) -> Vec<&'static str> {
        let page = self.page.clone();
        page.update(&mut self.cx, |page, _| std::mem::take(&mut page.said))
    }

    pub fn fields(&self) -> Vec<Retained<NSTextField>> {
        let mut found = Vec::new();
        collect(&self.native.contentView().unwrap(), &mut found);
        found
    }

    pub fn is_there(&self, kind: Kind) -> bool {
        let name = match kind {
            Kind::Hidden => c"ClowdermeetHiddenPassword",
            Kind::Shown => c"ClowdermeetShownPassword",
        };
        let class = AnyClass::get(name).expect("the field has been made");
        let field = self
            .fields()
            .into_iter()
            .find(|field| field.isKindOfClass(class))
            .expect("both are in the window");
        !field.isHiddenOrHasHiddenAncestor()
    }

    pub fn there(&self) -> Retained<NSTextField> {
        self.fields()
            .into_iter()
            .find(|field| !field.isHiddenOrHasHiddenAncestor())
            .expect("one of the two is there")
    }

    pub fn text(&self) -> String {
        let texts: Vec<_> = self
            .fields()
            .iter()
            .map(|field| field.stringValue().to_string())
            .filter(|text| !text.is_empty())
            .collect();
        assert!(texts.len() < 2, "both fields have a text");
        texts.into_iter().next().unwrap_or_default()
    }

    pub fn editor(&self) -> Retained<NSTextView> {
        let editor = self.there().currentEditor().expect("somebody types");
        editor.downcast().expect("AppKit says so")
    }

    /// For gpui and for AppKit alike.
    pub fn has_keys(&mut self) -> bool {
        let for_gpui = self.password_is_focused();
        let responder = self.native.firstResponder().unwrap();
        let for_app_kit = responder
            .downcast_ref::<NSView>()
            .is_some_and(|view| self.fields().iter().any(|field| view.isDescendantOf(field)));
        // Scrolled out it keeps the one and loses the other.
        assert!(for_gpui || !for_app_kit);
        for_app_kit
    }

    fn password_is_focused(&mut self) -> bool {
        let responder = self
            .page
            .read_with(&self.cx, |page, _| page.password.clone());
        let before = self.is_before();
        let eye = self.is_on_eye();
        let anything = self.with_window(|window, cx| window.focused(cx).is_some());
        responder.is_some() && anything && !before && !eye && !self.is_below_dialog()
    }

    fn is_below_dialog(&mut self) -> bool {
        self.page
            .read_with(&self.cx, |page, _| page.dialog.is_some())
    }

    pub fn is_before(&mut self) -> bool {
        let before = self.page.read_with(&self.cx, |page, _| page.before.clone());
        self.with_window(|window, cx| before.focus_handle(cx).is_focused(window))
    }

    pub fn is_on_eye(&mut self) -> bool {
        self.with_window(|window, _| {
            window
                .try_find("password-eye")
                .is_some_and(|eye| eye.focused() == Some(true))
        })
    }

    /// Where it is, counted from the upper left corner of the window.
    pub fn on_the_page(&self, view: &NSView) -> Bounds<Pixels> {
        let frame = view.convertRect_toView(view.bounds(), None);
        let height = self.native.contentView().unwrap().frame().size.height;
        let points = |length: f64| px(length as f32);
        Bounds::new(
            point(
                points(frame.origin.x),
                points(height - frame.origin.y - frame.size.height),
            ),
            size(points(frame.size.width), points(frame.size.height)),
        )
    }

    fn in_the_window(&self, at: Point<Pixels>) -> NSPoint {
        let height = self.native.contentView().unwrap().frame().size.height;
        NSPoint::new(at.x.as_f32().into(), height - f64::from(at.y.as_f32()))
    }

    pub fn mouse(&self, kind: NSEventType, at: Point<Pixels>) -> Retained<NSEvent> {
        NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind,
            self.in_the_window(at),
            NONE,
            0.0,
            self.native.windowNumber(),
            None,
            0,
            1,
            1.0,
        )
        .expect("a valid mouse event")
    }

    /// What gpui draws, and the field of macOS wherever gpui leaves room for it. The screen puts the two together in
    /// the same way, but nobody has seen this window there.
    pub fn picture(&mut self, save_as: Option<PathBuf>) -> Picture {
        let behind = Behind::new(&self.there(), &self.native);
        let frame = self.on_the_page(&self.there());
        let (mut image, scale) = self.with_window(|window, cx| {
            window.render_frame(cx);
            let image = window
                .render_to_image()
                .expect("a picture of our own window");
            (image, window.scale_factor())
        });
        let start = |length: Pixels| (length.as_f32() * scale).round() as isize;
        let (left, top) = (start(frame.left()), start(frame.top()));
        for (x, y, pixel) in image.enumerate_pixels_mut() {
            behind.below(x as isize - left, y as isize - top, &mut pixel.0);
        }
        if let Some(path) = save_as {
            image.save(path).expect("the picture is saved");
        }
        Picture {
            width: image.width(),
            pixels: image.pixels().map(|pixel| pixel.0).collect(),
        }
    }
}

fn collect(view: &NSView, found: &mut Vec<Retained<NSTextField>>) {
    for view in view.subviews() {
        match view.downcast::<NSTextField>() {
            Ok(field) => found.push(field),
            Err(view) => collect(&view, found),
        }
    }
}

pub fn spoken(field: &NSTextField) -> String {
    let editor = field.currentEditor().expect("somebody types");
    // SAFETY: the signature of NSAccessibility's method. The value of a text is a string.
    let value: Option<Retained<NSString>> = unsafe { msg_send![&*editor, accessibilityValue] };
    value.map(|value| value.to_string()).unwrap_or_default()
}

fn input_context(editor: &NSTextView) -> Option<Retained<NSTextInputContext>> {
    // SAFETY: the signature of NSView's method.
    unsafe { msg_send![editor, inputContext] }
}

/// Not a public name. None where macOS does not have it.
pub fn is_secure_for_macos(editor: &NSTextView) -> Option<bool> {
    let context = input_context(editor)?;
    let question = sel!(isSecureInputMode);
    let is_known = context.respondsToSelector(question);
    // SAFETY: it has been there, without arguments and with this answer, for as long as the name.
    is_known.then(|| unsafe { msg_send![&*context, isSecureInputMode] })
}

pub fn allowed_input_sources(editor: &NSTextView) -> Option<Vec<String>> {
    let allowed = input_context(editor)?.allowedInputSourceLocales()?;
    Some(allowed.iter().map(|name| name.to_string()).collect())
}

pub fn own_number() -> i32 {
    std::process::id().try_into().expect("macOS counts in i32")
}

/// The number of the program that keeps the keys from the others. It counts for the whole Mac: a locked screen has it too.
pub fn holder_of_secure_input() -> Option<i32> {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C-unwind" {
        fn CGSessionCopyCurrentDictionary() -> *mut NSDictionary<NSString, AnyObject>;
    }
    // SAFETY: gives a dictionary that belongs to the caller, or nothing.
    let session = unsafe { Retained::from_raw(CGSessionCopyCurrentDictionary()) }?;
    let number = session.objectForKey(&NSString::from_str("kCGSSessionSecureInputPID"))?;
    Some(number.downcast::<NSNumber>().ok()?.as_i32())
}

#[derive(Clone, Copy)]
pub struct Key {
    text: &'static str,
    code: u16,
    flags: NSEventModifierFlags,
}

pub const NONE: NSEventModifierFlags = NSEventModifierFlags::empty();
pub const SHIFT: NSEventModifierFlags = NSEventModifierFlags::Shift;
pub const OPTION: NSEventModifierFlags = NSEventModifierFlags::Option;
pub const CONTROL: NSEventModifierFlags = NSEventModifierFlags::Control;
pub const COMMAND: NSEventModifierFlags = NSEventModifierFlags::Command;

const fn plain(text: &'static str, code: u16) -> Key {
    Key {
        text,
        code,
        flags: NONE,
    }
}

pub const RETURN: Key = plain("\r", 36);
pub const TAB: Key = plain("\t", 48);
pub const ESCAPE: Key = plain("\u{1b}", 53);
pub const ENTER: Key = Key {
    flags: NSEventModifierFlags::NumericPad,
    ..plain("\u{3}", 76)
};
pub const F5: Key = Key {
    flags: NSEventModifierFlags::Function,
    ..plain("\u{F708}", 96)
};

/// The codes of an American keyboard.
pub fn key(letter: char) -> Key {
    match letter {
        'a' => plain("a", 0),
        'b' => plain("b", 11),
        'c' => plain("c", 8),
        'd' => plain("d", 2),
        'v' => plain("v", 9),
        'x' => plain("x", 7),
        'z' => plain("z", 6),
        _ => panic!("no code for {letter}"),
    }
}
