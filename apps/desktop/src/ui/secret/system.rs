//! The password field of macOS.
//!
//! There are two fields in the same place, and one of them is there at a time: the one of macOS with dots, and a plain
//! one that shows the password. Neither takes part in input methods, and other programs do not see the keys of either.
//! For the hidden password macOS sees to that, for the shown one the code below does.
//!
//! gpui decides which of its elements has the keyboard, and takes it back from AppKit if that thinks otherwise. If
//! AppKit ends the typing on its own, the two can go on about it for ever, until the program dies. So the commands that
//! would do that, such as Return and Tab, never reach a field, and nothing here switches a field off, hides it or ends
//! its editing.
//!
//! AppKit calls the code below in the middle of its work. It only passes on what happened, and never calls gpui.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::ptr::NonNull;
use std::rc::Rc;

use anyhow::Context as _;
use clowdermeet_protocol::Password;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, FocusHandle, Focusable as _, NativeView, Pixels, Rgba, Window, div, px,
};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, ProtocolObject, Sel};
use objc2::{
    ClassType as _, DefinedClass as _, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    sel,
};
use objc2_app_kit::{
    NSAccessibility as _, NSAllRomanInputSourcesLocaleIdentifier, NSAppearance,
    NSAppearanceCustomization as _, NSAppearanceNameDarkAqua, NSApplication,
    NSApplicationDidBecomeActiveNotification, NSApplicationDidResignActiveNotification,
    NSBackgroundColorAttributeName, NSColor, NSControl, NSControlTextEditingDelegate, NSEvent,
    NSEventModifierFlags, NSFocusRingType, NSFont, NSMenu, NSPasteboardType, NSSecureTextField,
    NSSecureTextFieldCell, NSText, NSTextField, NSTextFieldCell, NSTextFieldDelegate,
    NSTextInputTraitType, NSTextView, NSView, NSWindow, NSWindowDidBecomeKeyNotification,
    NSWindowDidResignKeyNotification, NSWindowWillCloseNotification, NSWritingToolsBehavior,
};
use objc2_foundation::{
    NSArray, NSDictionary, NSNotification, NSNotificationCenter, NSObject, NSObjectProtocol,
    NSPoint, NSRange, NSRect, NSSize, NSString, NSUndoManager, ns_string,
};

use super::input::{SecureInput, Signal};
use super::{SecretField, SecretLook, Word, Words, letters, without_control};
use crate::ui::theme;

/// None if gpui cannot show a field of macOS. The app has no password field then.
pub fn make(
    look: SecretLook,
    words: Words,
    window: &mut Window,
    cx: &mut App,
) -> Option<Rc<dyn SecretField>> {
    match System::new(look, words, window, cx) {
        Ok(field) => Some(Rc::new(field)),
        Err(error) => {
            tracing::error!(%error, "there is no field for passwords");
            None
        }
    }
}

struct System {
    hidden: Place,
    shown: Place,
    is_shown: Cell<bool>,
    text_size: Cell<Pixels>,
    /// AppKit does not keep it.
    _listener: Retained<Listener>,
}

/// One of the two fields, and where it stands in the window.
struct Place {
    field: Retained<NSTextField>,
    undo: Retained<NSUndoManager>,
    /// Set if the next typing goes on behind the text. By itself a field selects everything.
    goes_on: Rc<Cell<bool>>,
    view: NativeView,
}

impl System {
    fn new(
        look: SecretLook,
        words: Words,
        window: &mut Window,
        cx: &mut App,
    ) -> anyhow::Result<Self> {
        let main_thread = MainThreadMarker::new().context("not on the main thread")?;
        let listener = Listener::new(words, main_thread);
        let mut place = |kind| {
            let own = Own::new(kind, cx, main_thread);
            let (undo, goes_on) = (own.undo.clone(), own.goes_on.clone());
            let field: Retained<NSTextField> = match kind {
                Kind::Hidden => Retained::into_super(Hidden::new(own, main_thread)).into_super(),
                Kind::Shown => Retained::into_super(Shown::new(own, main_thread)),
            };
            dress(&field, &look);
            // SAFETY: the listener lives as long as the field, which only this struct has.
            unsafe { field.setDelegate(Some(ProtocolObject::from_ref(&*listener))) };
            // SAFETY: a live view that is nowhere else, and nobody but gpui moves or hides it.
            let view = unsafe { NativeView::new(NonNull::from(&*field).cast(), window, cx) }?;
            view.set_background(look.background, cx);
            anyhow::Ok(Place {
                field,
                undo,
                goes_on,
                view,
            })
        };
        Ok(Self {
            hidden: place(Kind::Hidden)?,
            shown: place(Kind::Shown)?,
            is_shown: Cell::new(false),
            text_size: Cell::new(look.text_size),
            _listener: listener,
        })
    }

    fn now(&self) -> &Place {
        match self.is_shown.get() {
            true => &self.shown,
            false => &self.hidden,
        }
    }
}

impl SecretField for System {
    fn render(&self, window: &mut Window, _: &mut App) -> AnyElement {
        let text_size = px(letters(window).size);
        if self.text_size.replace(text_size) != text_size {
            for place in [&self.hidden, &self.shown] {
                place.field.setFont(Some(&font(text_size)));
            }
        }
        // It is opaque, so it leaves out the borders and the round corners.
        div()
            .size_full()
            .py(px(1.))
            .pl(px(14. - BESIDE_TEXT))
            .child(self.now().view.clone())
            .into_any_element()
    }

    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.now().view.focus_handle(cx)
    }

    fn read(&self, _: &App) -> Password {
        Password(self.now().field.stringValue().to_string())
    }

    fn is_empty(&self, _: &App) -> bool {
        self.now().field.stringValue().is_empty()
    }

    fn clear(&self, _: &mut Window, _: &mut App) {
        self.hidden.empty();
        self.shown.empty();
    }

    /// The other field takes over the text and the keyboard.
    fn show(&self, shown: bool, window: &mut Window, cx: &mut App) {
        if self.is_shown.get() == shown {
            return;
        }
        let before = self.now();
        self.is_shown.set(shown);
        let now = self.now();
        now.field.setStringValue(&before.field.stringValue());
        now.goes_on.set(true);
        now.view.focus_handle(cx).focus(window, cx);
        before.empty();
    }
}

impl Drop for System {
    fn drop(&mut self) {
        self.hidden.empty();
        self.shown.empty();
    }
}

impl Place {
    fn empty(&self) {
        self.field.setStringValue(ns_string!(""));
        self.undo.removeAllActions();
    }
}

/// What AppKit leaves free on both sides of a text.
const BESIDE_TEXT: f32 = 2.;

fn dress(field: &NSTextField, look: &SecretLook) {
    field.setBordered(false);
    field.setBezeled(false);
    field.setDrawsBackground(false);
    field.setFocusRingType(NSFocusRingType::None);
    field.setTextColor(Some(&color(theme::TEXT)));
    field.setFont(Some(&font(look.text_size)));
    // SAFETY: a name that AppKit gives.
    let dark = NSAppearance::appearanceNamed(unsafe { NSAppearanceNameDarkAqua });
    field.setAppearance(dark.as_deref());
    field.setUsesSingleLineMode(true);
    if let Some(cell) = field.cell()
        && let Some(cell) = cell.downcast_ref::<NSTextFieldCell>()
    {
        cell.setWraps(false);
        cell.setScrollable(true);
        // Input methods would learn what is typed. AppKit hands this to the editor each time the field gets the keyboard,
        // and forgets it if it is set there. The hidden field has it by itself.
        // SAFETY: a name that AppKit gives.
        let latin = unsafe { NSAllRomanInputSourcesLocaleIdentifier };
        cell.setAllowedInputSourceLocales(Some(&NSArray::from_slice(&[latin])));
    }
    field.setAccessibilityLabel(Some(&NSString::from_str(&look.label)));
}

fn font(size: Pixels) -> Retained<NSFont> {
    NSFont::systemFontOfSize(size.as_f32().into())
}

fn color(color: impl Into<Rgba>) -> Retained<NSColor> {
    let Rgba { r, g, b, a } = color.into();
    NSColor::colorWithSRGBRed_green_blue_alpha(r.into(), g.into(), b.into(), a.into())
}

/// What becomes of a command that AppKit makes of a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// It means this, and the field never hears of it.
    Means(Word),
    /// Nothing happens, and the field never hears of it either.
    Nothing,
    /// The field does it, as moving in the text and deleting.
    TheField,
}

pub fn answer(command: &str) -> Answer {
    match command {
        "insertNewline:" | "insertLineBreak:" | "insertNewlineIgnoringFieldEditor:" => {
            Answer::Means(Word::Send)
        }
        "insertTab:" | "selectNextKeyView:" => Answer::Means(Word::Next),
        "insertBacktab:" | "selectPreviousKeyView:" => Answer::Means(Word::Previous),
        "cancelOperation:" => Answer::Means(Word::Leave),
        "complete:" => Answer::Nothing,
        _ if command.starts_with("insert") => Answer::Nothing,
        _ => Answer::TheField,
    }
}

define_class!(
    /// Hears what happens in both fields.
    // SAFETY: NSObject asks nothing of its subclasses, and there is no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "ClowdermeetPasswordListener"]
    #[ivars = Words]
    struct Listener;

    unsafe impl NSObjectProtocol for Listener {}

    unsafe impl NSControlTextEditingDelegate for Listener {
        #[unsafe(method(control:textView:doCommandBySelector:))]
        fn command(&self, _: &NSControl, editor: &NSTextView, command: Sel) -> bool {
            let answer = answer(&command.name().to_string_lossy());
            if let Answer::Means(word) = answer {
                self.tell(word);
            }
            // The Mac would beep at a command that nobody knows, and the other fields of the app do not either.
            answer != Answer::TheField || !editor.respondsToSelector(command)
        }

        #[unsafe(method(controlTextDidChange:))]
        fn changed(&self, _: &NSNotification) {
            self.tell(Word::Changed);
        }
    }

    unsafe impl NSTextFieldDelegate for Listener {}
);

impl Listener {
    fn new(words: Words, main_thread: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(main_thread).set_ivars(words);
        // SAFETY: the signature of NSObject's method.
        unsafe { msg_send![super(this), init] }
    }

    fn tell(&self, word: Word) {
        // Nobody listens any more if the form is gone.
        let _ = self.ivars().send(word);
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Hidden,
    Shown,
}

/// What a field has besides what AppKit gives it.
struct Own {
    /// For the shown password only. The hidden one gets its editor from macOS.
    editor: Option<Retained<Editor>>,
    /// By itself the window would keep what was typed.
    undo: Retained<NSUndoManager>,
    goes_on: Rc<Cell<bool>>,
    /// AppKit is just taking the editor away.
    is_ending: Cell<bool>,
    caret: Retained<NSColor>,
    selection: Retained<NSColor>,
}

impl Own {
    fn new(kind: Kind, cx: &App, main_thread: MainThreadMarker) -> Self {
        Self {
            editor: match kind {
                Kind::Hidden => None,
                Kind::Shown => Some(Editor::new(main_thread)),
            },
            undo: NSUndoManager::new(main_thread),
            goes_on: Rc::default(),
            is_ending: Cell::new(false),
            caret: color(cx.theme().caret),
            selection: color(cx.theme().selection),
        }
    }

    /// Runs each time before somebody types into the field.
    fn prepare(&self, editor: &NSTextView) {
        editor.setAllowsUndo(true);
        editor.setInsertionPointColor(Some(&self.caret));
        // SAFETY: a name that AppKit gives.
        let selected = unsafe { NSBackgroundColorAttributeName };
        let color: &AnyObject = &self.selection;
        let attributes = NSDictionary::from_slices(&[selected], &[color]);
        // SAFETY: this attribute is a colour.
        unsafe { editor.setSelectedTextAttributes(&attributes) };
        if self.editor.is_some() {
            tell_nobody(editor);
        }
    }

    /// The field has got the keyboard.
    fn begin(&self, field: &NSTextField) {
        if self.goes_on.take()
            && let Some(editor) = field.currentEditor()
        {
            editor.setSelectedRange(NSRange::new(editor.string().length(), 0));
        }
    }

    /// The app has no menu that would do this for the keys. False if the key is not one of them.
    fn shortcut(&self, field: &NSTextField, event: &NSEvent) -> bool {
        const COMMAND: NSEventModifierFlags = NSEventModifierFlags::Command;
        const SHIFT: NSEventModifierFlags = NSEventModifierFlags::Shift;
        let others = NSEventModifierFlags::Control | NSEventModifierFlags::Option;
        let held = event.modifierFlags() & (COMMAND | SHIFT | others);
        let (Some(editor), Some(key)) = (field.currentEditor(), event.characters()) else {
            return false;
        };
        let is_shown = self.editor.is_some();
        // SAFETY of the calls below: anybody may be the sender, and there is none.
        match key.to_string().to_lowercase().as_str() {
            "a" if held == COMMAND => unsafe { editor.selectAll(None) },
            "v" if held == COMMAND => unsafe { editor.paste(None) },
            "c" if held == COMMAND && is_shown => unsafe { editor.copy(None) },
            "x" if held == COMMAND && is_shown => unsafe { editor.cut(None) },
            // A hidden password does not leave the field.
            "c" | "x" if held == COMMAND => {}
            "z" if held == COMMAND => self.undo.undo(),
            "z" if held == COMMAND | SHIFT => self.undo.redo(),
            _ => return false,
        }
        true
    }

    /// Whether the text goes in as it is. If not, what is left of it has been put in instead.
    fn takes(&self, text: Option<&NSString>, range: NSRange, editor: &NSTextView) -> bool {
        let Some(text) = text.map(ToString::to_string) else {
            return true;
        };
        let Cow::Owned(clean) = without_control(&text) else {
            return true;
        };
        if !clean.is_empty() {
            let clean = NSString::from_str(&clean);
            // SAFETY: the signature of NSTextInputClient's method, which takes a string.
            unsafe { msg_send![editor, insertText: &*clean, replacementRange: range] }
        }
        false
    }
}

/// In the middle of the cell. By itself AppKit writes at the upper edge.
fn in_the_middle(room: NSRect, font: Option<&NSFont>) -> NSRect {
    let Some(font) = font else {
        return room;
    };
    let height = (font.ascender() - font.descender() + font.leading()).ceil();
    let above = ((room.size.height - height) / 2.).floor().max(0.);
    NSRect::new(
        NSPoint::new(room.origin.x, room.origin.y + above),
        NSSize::new(room.size.width, room.size.height - 2. * above),
    )
}

/// A field with its cell. Both kinds change the same about what AppKit gives them.
macro_rules! field {
    ($field:ident, $field_name:literal: $field_super:ty, $cell:ident, $cell_name:literal: $cell_super:ty) => {
        define_class!(
            // SAFETY: what is overridden calls the superclass, and there is no Drop.
            #[unsafe(super($field_super))]
            #[thread_kind = MainThreadOnly]
            #[name = $field_name]
            #[ivars = Own]
            struct $field;

            impl $field {
                #[unsafe(method(cellClass))]
                fn cell_class() -> Option<&'static AnyClass> {
                    Some($cell::class())
                }

                // gpui gives the keyboard back to the field that it thinks has it, also while AppKit still takes the
                // editor away. The two would go on for ever, so the field does not want it then.
                #[unsafe(method(becomeFirstResponder))]
                fn become_first_responder(&self) -> bool {
                    let accepted = !self.ivars().is_ending.get()
                        // SAFETY: the signature of the method.
                        && unsafe { msg_send![super(self), becomeFirstResponder] };
                    if accepted {
                        self.ivars().begin(self);
                    }
                    accepted
                }

                #[unsafe(method(textDidEndEditing:))]
                fn ended(&self, about: &NSNotification) {
                    self.ivars().is_ending.set(true);
                    // SAFETY: the signature of the method.
                    let _: () = unsafe { msg_send![super(self), textDidEndEditing: about] };
                    self.ivars().is_ending.set(false);
                }

                // While somebody types, a click above or below the line belongs to the line too. If the field got it,
                // AppKit would begin anew and select everything.
                #[unsafe(method_id(hitTest:))]
                fn hit_test(&self, at: NSPoint) -> Option<Retained<NSView>> {
                    // SAFETY: the signature of the method.
                    let hit: Option<Retained<NSView>> = unsafe { msg_send![super(self), hitTest: at] };
                    match (hit, self.currentEditor()) {
                        (Some(hit), Some(editor)) if !hit.isDescendantOf(&editor) => {
                            Some(editor.into_super())
                        }
                        (hit, _) => hit,
                    }
                }

                #[unsafe(method(performKeyEquivalent:))]
                fn perform_key_equivalent(&self, event: &NSEvent) -> bool {
                    self.ivars().shortcut(self, event)
                        // SAFETY: the signature of the method.
                        || unsafe { msg_send![super(self), performKeyEquivalent: event] }
                }

                // A field is the delegate of its editor, so it hears of this and of the next one.
                #[unsafe(method(textView:shouldChangeTextInRange:replacementString:))]
                fn should_change(
                    &self,
                    editor: &NSTextView,
                    range: NSRange,
                    text: Option<&NSString>,
                ) -> bool {
                    self.ivars().takes(text, range, editor)
                }

                #[unsafe(method_id(undoManagerForTextView:))]
                fn undo_manager(&self, _: &NSTextView) -> Option<Retained<NSUndoManager>> {
                    Some(self.ivars().undo.clone())
                }
            }
        );

        impl $field {
            fn new(own: Own, main_thread: MainThreadMarker) -> Retained<Self> {
                let this = Self::alloc(main_thread).set_ivars(own);
                // SAFETY: the signature of NSView's method.
                unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] }
            }
        }

        define_class!(
            // AppKit copies cells byte by byte, so this one has nothing of its own.
            // SAFETY: what is overridden calls the superclass, and there is no Drop.
            #[unsafe(super($cell_super))]
            #[thread_kind = MainThreadOnly]
            #[name = $cell_name]
            struct $cell;

            impl $cell {
                #[unsafe(method(drawingRectForBounds:))]
                fn drawing_rect(&self, bounds: NSRect) -> NSRect {
                    // SAFETY: the signature of the method.
                    let room = unsafe { msg_send![super(self), drawingRectForBounds: bounds] };
                    in_the_middle(room, self.font().as_deref())
                }

                // The two ways in which a field gets its editor. They do not ask the method above.
                #[unsafe(method(editWithFrame:inView:editor:delegate:event:))]
                fn edit(
                    &self,
                    frame: NSRect,
                    view: &NSView,
                    editor: &NSText,
                    delegate: Option<&AnyObject>,
                    event: Option<&NSEvent>,
                ) {
                    let frame = in_the_middle(frame, self.font().as_deref());
                    // SAFETY: the signature of the method.
                    unsafe {
                        msg_send![super(self), editWithFrame: frame, inView: view, editor: editor, delegate: delegate, event: event]
                    }
                }

                #[unsafe(method(selectWithFrame:inView:editor:delegate:start:length:))]
                fn select(
                    &self,
                    frame: NSRect,
                    view: &NSView,
                    editor: &NSText,
                    delegate: Option<&AnyObject>,
                    start: isize,
                    length: isize,
                ) {
                    let frame = in_the_middle(frame, self.font().as_deref());
                    // SAFETY: the signature of the method.
                    unsafe {
                        msg_send![super(self), selectWithFrame: frame, inView: view, editor: editor, delegate: delegate, start: start, length: length]
                    }
                }

                #[unsafe(method_id(fieldEditorForView:))]
                fn editor_for(&self, view: &NSView) -> Option<Retained<NSTextView>> {
                    let own = view.downcast_ref::<$field>().map(|field| field.ivars());
                    match own.and_then(|own| own.editor.clone()) {
                        Some(editor) => Some(Retained::into_super(editor)),
                        // SAFETY: the signature of the method.
                        None => unsafe { msg_send![super(self), fieldEditorForView: view] },
                    }
                }

                #[unsafe(method_id(setUpFieldEditorAttributes:))]
                fn set_up(&self, editor: &NSText) -> Retained<NSText> {
                    // SAFETY: the signature of the method.
                    let editor: Retained<NSText> =
                        unsafe { msg_send![super(self), setUpFieldEditorAttributes: editor] };
                    // SAFETY: AppKit has just asked for this field to be typed into, so it is there.
                    let view = unsafe { self.controlView() };
                    if let Some(view) = view
                        && let Some(field) = view.downcast_ref::<$field>()
                        && let Some(editor) = editor.downcast_ref::<NSTextView>()
                    {
                        field.ivars().prepare(editor);
                    }
                    editor
                }
            }
        );
    };
}

field!(
    Hidden, "ClowdermeetHiddenPassword": NSSecureTextField,
    HiddenCell, "ClowdermeetHiddenPasswordCell": NSSecureTextFieldCell
);
field!(
    Shown, "ClowdermeetShownPassword": NSTextField,
    ShownCell, "ClowdermeetShownPasswordCell": NSTextFieldCell
);

define_class!(
    /// Takes the keys for the shown password. The one that AppKit lends to every plain field has ways out for the text,
    /// which the one for hidden passwords has not. This one has none either, except copying.
    // SAFETY: what is overridden calls the superclass where that has anything to do, and there is no Drop.
    #[unsafe(super(NSTextView))]
    #[thread_kind = MainThreadOnly]
    #[name = "ClowdermeetShownPasswordEditor"]
    #[ivars = RefCell<SecureInput>]
    struct Editor;

    impl Editor {
        #[unsafe(method(becomeFirstResponder))]
        fn become_first_responder(&self) -> bool {
            // SAFETY: the signature of the method.
            let accepted: bool = unsafe { msg_send![super(self), becomeFirstResponder] };
            if accepted {
                let main_thread = self.mtm();
                let window = self.window().is_some_and(|window| window.isKeyWindow());
                self.hear(Signal::Window(window));
                self.hear(Signal::App(NSApplication::sharedApplication(main_thread).isActive()));
                self.hear(Signal::Editor(true));
            }
            accepted
        }

        #[unsafe(method(resignFirstResponder))]
        fn resign_first_responder(&self) -> bool {
            // SAFETY: the signature of the method.
            let accepted: bool = unsafe { msg_send![super(self), resignFirstResponder] };
            if accepted {
                self.hear(Signal::Editor(false));
            }
            accepted
        }

        // What macOS says when a window or the app gets the keys is not always so any more, or not yet. So this looks.
        #[unsafe(method(clowdermeetWindowGotKeys:))]
        fn window_got_keys(&self, about: &NSNotification) {
            if let Some(window) = self.window_of(about) {
                self.hear(Signal::Window(window.isKeyWindow()));
            }
        }

        #[unsafe(method(clowdermeetWindowLostKeys:))]
        fn window_lost_keys(&self, about: &NSNotification) {
            if self.window_of(about).is_some() {
                self.hear(Signal::Window(false));
            }
        }

        #[unsafe(method(clowdermeetWindowCloses:))]
        fn window_closes(&self, about: &NSNotification) {
            if self.window_of(about).is_some() {
                self.hear(Signal::Closing);
            }
        }

        #[unsafe(method(clowdermeetAppGotKeys:))]
        fn app_got_keys(&self, _: &NSNotification) {
            self.hear(Signal::App(NSApplication::sharedApplication(self.mtm()).isActive()));
        }

        #[unsafe(method(clowdermeetAppLostKeys:))]
        fn app_lost_keys(&self, _: &NSNotification) {
            self.hear(Signal::App(false));
        }

        // No menu, so nothing in it that looks up, translates, searches, shares or speaks.
        #[unsafe(method_id(menuForEvent:))]
        fn menu(&self, _: &NSEvent) -> Option<Retained<NSMenu>> {
            None
        }

        // No services.
        #[unsafe(method_id(validRequestorForSendType:returnType:))]
        fn requestor(
            &self,
            _: Option<&NSPasteboardType>,
            _: Option<&NSPasteboardType>,
        ) -> Option<Retained<AnyObject>> {
            None
        }

        // Nothing is dragged out.
        #[unsafe(method(dragSelectionWithEvent:offset:slideBack:))]
        fn drag(&self, _: &NSEvent, _: NSSize, _: bool) -> bool {
            false
        }

        // Pressing hard does not look anything up.
        #[unsafe(method(quickLookWithEvent:))]
        fn look_up(&self, _: &NSEvent) {}
    }
);

impl Editor {
    fn new(main_thread: MainThreadMarker) -> Retained<Self> {
        let input = RefCell::new(SecureInput::of_this_mac());
        let this = Self::alloc(main_thread).set_ivars(input);
        // SAFETY: the signature of NSView's method.
        let this: Retained<Self> = unsafe { msg_send![super(this), initWithFrame: NSRect::ZERO] };
        this.setFieldEditor(true);
        this.setRichText(false);
        // SAFETY: names that AppKit gives.
        let news = unsafe {
            [
                (
                    NSWindowDidBecomeKeyNotification,
                    sel!(clowdermeetWindowGotKeys:),
                ),
                (
                    NSWindowDidResignKeyNotification,
                    sel!(clowdermeetWindowLostKeys:),
                ),
                (
                    NSWindowWillCloseNotification,
                    sel!(clowdermeetWindowCloses:),
                ),
                (
                    NSApplicationDidBecomeActiveNotification,
                    sel!(clowdermeetAppGotKeys:),
                ),
                (
                    NSApplicationDidResignActiveNotification,
                    sel!(clowdermeetAppLostKeys:),
                ),
            ]
        };
        let center = NSNotificationCenter::defaultCenter();
        for (name, method) in news {
            // SAFETY: the methods above take a notification. The center forgets the editor when it goes.
            unsafe { center.addObserver_selector_name_object(&this, method, Some(name), None) };
        }
        this
    }

    fn hear(&self, signal: Signal) {
        self.ivars().borrow_mut().hear(signal);
    }

    /// The own window, if the news are about it.
    fn window_of(&self, about: &NSNotification) -> Option<Retained<NSWindow>> {
        let window = self.window()?;
        let object = about.object()?;
        std::ptr::eq(Retained::as_ptr(&object).cast(), Retained::as_ptr(&window)).then_some(window)
    }
}

/// Switches off whatever reads or changes a text on its own.
fn tell_nobody(editor: &NSTextView) {
    editor.setContinuousSpellCheckingEnabled(false);
    editor.setGrammarCheckingEnabled(false);
    editor.setAutomaticSpellingCorrectionEnabled(false);
    editor.setAutomaticTextReplacementEnabled(false);
    editor.setAutomaticQuoteSubstitutionEnabled(false);
    editor.setAutomaticDashSubstitutionEnabled(false);
    editor.setAutomaticLinkDetectionEnabled(false);
    editor.setAutomaticDataDetectionEnabled(false);
    editor.setAutomaticTextCompletionEnabled(false);
    editor.setEnabledTextCheckingTypes(0);
    editor.setSmartInsertDeleteEnabled(false);
    // Pressing hard looks a word up without asking the editor.
    let hard = AnyClass::get(c"NSImmediateActionGestureRecognizer");
    for recognizer in editor.gestureRecognizers() {
        if hard.is_some_and(|hard| recognizer.isKindOfClass(hard)) {
            recognizer.setEnabled(false);
        }
    }
    // The two below are not in every macOS on which the app runs.
    if editor.respondsToSelector(sel!(setInlinePredictionType:)) {
        editor.setInlinePredictionType(NSTextInputTraitType::No);
    }
    if editor.respondsToSelector(sel!(setWritingToolsBehavior:)) {
        editor.setWritingToolsBehavior(NSWritingToolsBehavior::None);
        editor.setMathExpressionCompletionType(NSTextInputTraitType::No);
    }
}
