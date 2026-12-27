//! What the program makes AppKit believe. It changes nothing outside of this program: no window comes to the front, no
//! other app loses the keyboard, and nobody's clipboard is read or written.

use std::cell::OnceCell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::{ClassType as _, MainThreadMarker, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationDidBecomeActiveNotification,
    NSApplicationDidResignActiveNotification, NSEvent, NSEventType, NSPasteboard,
    NSPasteboardTypeString, NSTextView, NSWindow,
};
use objc2_foundation::{NSArray, NSNotificationCenter, NSString};

static WINDOW_HAS_KEYS: AtomicBool = AtomicBool::new(false);
static APP_IS_ACTIVE: AtomicBool = AtomicBool::new(false);
static WANTS_THE_SCREEN: AtomicBool = AtomicBool::new(false);
static WOULD_BEEP: AtomicBool = AtomicBool::new(false);

/// What AppKit itself does with an event of a window.
static SEND_EVENT: OnceLock<Imp> = OnceLock::new();

thread_local! {
    static CLIPBOARD: OnceCell<Retained<NSPasteboard>> = const { OnceCell::new() };
}

/// Call it before there is a window.
pub fn prepare() {
    type Asked = extern "C-unwind" fn(&AnyObject, Sel) -> Bool;
    type Told = extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject);
    let ask = |method: Asked| {
        // SAFETY: every method is kept as a function without a signature.
        unsafe { std::mem::transmute::<Asked, Imp>(method) }
    };
    let tell = |method: Told| {
        // SAFETY: as above.
        unsafe { std::mem::transmute::<Told, Imp>(method) }
    };
    instead_of(NSWindow::class(), sel!(isKeyWindow), ask(is_key_window));
    instead_of(NSApplication::class(), sel!(isActive), ask(is_active_app));
    for method in [
        sel!(makeKeyWindow),
        sel!(makeKeyAndOrderFront:),
        sel!(orderFront:),
        sel!(orderFrontRegardless),
    ] {
        instead_of(NSWindow::class(), method, tell(to_the_front));
    }
    for method in [sel!(activate), sel!(activateIgnoringOtherApps:)] {
        instead_of(NSApplication::class(), method, tell(to_the_front));
    }
    let send = instead_of(NSWindow::class(), sel!(sendEvent:), tell(send_event));
    SEND_EVENT.set(send).expect("it is prepared only once");
    instead_of(
        NSWindow::class(),
        sel!(doCommandBySelector:),
        tell(unknown_command),
    );
    instead_of(NSTextView::class(), sel!(paste:), tell(paste));
    instead_of(NSTextView::class(), sel!(copy:), tell(copy));
    instead_of(NSTextView::class(), sel!(cut:), tell(cut));
}

/// The clipboard would stay behind.
pub fn end() {
    // SAFETY: the signature of the method. Nobody uses the clipboard after this.
    unsafe { msg_send![&*board(), releaseGlobally] }
}

/// Gives what AppKit had there.
fn instead_of(class: &AnyClass, method: Sel, ours: Imp) -> Imp {
    let method = class.instance_method(method).expect("AppKit has it");
    // SAFETY: the functions below have the signatures of the methods.
    unsafe { method.set_implementation(ours) }
}

extern "C-unwind" fn is_key_window(_: &AnyObject, _: Sel) -> Bool {
    Bool::new(WINDOW_HAS_KEYS.load(Ordering::Relaxed))
}

extern "C-unwind" fn is_active_app(_: &AnyObject, _: Sel) -> Bool {
    Bool::new(APP_IS_ACTIVE.load(Ordering::Relaxed))
}

/// For whatever would show the window or take the keys of the Mac. A method with fewer arguments does not look at the
/// others.
extern "C-unwind" fn to_the_front(_: &AnyObject, _: Sel, _: *mut AnyObject) {
    WANTS_THE_SCREEN.store(true, Ordering::Relaxed);
}

/// Whether something wanted to come to the front since the last time.
pub fn wanted_the_screen() -> bool {
    WANTS_THE_SCREEN.swap(false, Ordering::Relaxed)
}

/// AppKit brings a window to the front when somebody presses the mouse in it. Here the press only goes where it belongs.
extern "C-unwind" fn send_event(window: &AnyObject, method: Sel, event: *mut AnyObject) {
    // SAFETY: AppKit and this program send events to windows, on the main thread.
    let (own, press) = unsafe {
        let window = window.downcast_ref::<NSWindow>().expect("a window");
        (window, &*event.cast::<NSEvent>())
    };
    if press.r#type() != NSEventType::LeftMouseDown {
        type Told = extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject);
        let send = *SEND_EVENT.get().expect("it was there before");
        // SAFETY: the method had this signature.
        let send = unsafe { std::mem::transmute::<Imp, Told>(send) };
        return send(window, method, event);
    }
    let content = own.contentView().expect("our window has a content");
    if let Some(hit) = content.hitTest(press.locationInWindow()) {
        if hit.acceptsFirstResponder() {
            own.makeFirstResponder(Some(&hit));
        }
        hit.mouseDown(press);
    }
}

/// A command arrives at the window when nobody in it knows it, and the window beeps.
extern "C-unwind" fn unknown_command(_: &AnyObject, _: Sel, _: *mut AnyObject) {
    WOULD_BEEP.store(true, Ordering::Relaxed);
}

/// Whether the Mac would have beeped since the last time.
pub fn would_have_beeped() -> bool {
    WOULD_BEEP.swap(false, Ordering::Relaxed)
}

pub fn has_keys(window: &NSWindow, keys: bool) {
    WINDOW_HAS_KEYS.store(keys, Ordering::Relaxed);
    match keys {
        true => window.becomeKeyWindow(),
        false => window.resignKeyWindow(),
    }
}

pub fn is_active(active: bool) {
    APP_IS_ACTIVE.store(active, Ordering::Relaxed);
    let main_thread = MainThreadMarker::new().expect("gpui runs us on the main thread");
    // SAFETY: names that AppKit gives.
    let news = unsafe {
        match active {
            true => NSApplicationDidBecomeActiveNotification,
            false => NSApplicationDidResignActiveNotification,
        }
    };
    let app = NSApplication::sharedApplication(main_thread);
    let center = NSNotificationCenter::defaultCenter();
    // SAFETY: these come from the app.
    unsafe { center.postNotificationName_object(news, Some(&app)) };
}

fn board() -> Retained<NSPasteboard> {
    CLIPBOARD.with(|board| {
        board
            .get_or_init(NSPasteboard::pasteboardWithUniqueName)
            .clone()
    })
}

pub fn clipboard(text: &str) {
    let board = board();
    board.clearContents();
    // SAFETY: a name that AppKit gives.
    board.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString });
}

pub fn on_clipboard() -> String {
    // SAFETY: a name that AppKit gives.
    let text = board().stringForType(unsafe { NSPasteboardTypeString });
    text.map(|text| text.to_string()).unwrap_or_default()
}

extern "C-unwind" fn paste(editor: &AnyObject, _: Sel, _: *mut AnyObject) {
    // SAFETY: the signature of NSTextView's method.
    let _: bool = unsafe { msg_send![editor, readSelectionFromPasteboard: &*board()] };
}

extern "C-unwind" fn copy(editor: &AnyObject, _: Sel, _: *mut AnyObject) {
    // SAFETY: the signatures of NSTextView's methods. It writes only under the names that it gives itself.
    let _: bool = unsafe {
        let types: Retained<NSArray<NSString>> = msg_send![editor, writablePasteboardTypes];
        msg_send![editor, writeSelectionToPasteboard: &*board(), types: &*types]
    };
}

extern "C-unwind" fn cut(editor: &AnyObject, method: Sel, sender: *mut AnyObject) {
    copy(editor, method, sender);
    // SAFETY: the signature of NSText's method.
    unsafe { msg_send![editor, delete: sender] }
}
