//! Keeps the keys from other programs while a password is shown.
//!
//! The password field of macOS does so by itself. The field that shows a password is a plain one, so the app has to
//! switch secure event input on for it. That counts for the whole Mac, and other programs miss their keys as long as
//! it is on. So it is on only while somebody really types into the field, and off again whatever happens to it.

use std::sync::atomic::{AtomicUsize, Ordering};

/// What has changed for the field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// Its editor gets the keys of the window, or not any more.
    Editor(bool),
    /// Its window gets the keys of the app.
    Window(bool),
    /// The app gets the keys of the Mac.
    App(bool),
    /// Its window closes. The editor is not told that it gets no more keys then.
    Closing,
}

/// Secure event input for one field. It is on exactly while the field gets the keys of the Mac, and off at the latest
/// when this is dropped.
pub struct SecureInput {
    editor: bool,
    window: bool,
    app: bool,
    is_on: bool,
    switch: Box<dyn Fn(bool)>,
}

impl SecureInput {
    pub fn of_this_mac() -> Self {
        Self::new(switch)
    }

    /// `switch` hears true and false in turn, beginning with true.
    pub fn new(switch: impl Fn(bool) + 'static) -> Self {
        Self {
            editor: false,
            window: false,
            app: false,
            is_on: false,
            switch: Box::new(switch),
        }
    }

    pub fn hear(&mut self, signal: Signal) {
        match signal {
            Signal::Editor(has_keys) => self.editor = has_keys,
            Signal::Window(has_keys) => self.window = has_keys,
            Signal::App(has_keys) => self.app = has_keys,
            Signal::Closing => (self.editor, self.window) = (false, false),
        }
        self.turn(self.editor && self.window && self.app);
    }

    fn turn(&mut self, on: bool) {
        if self.is_on != on {
            self.is_on = on;
            (self.switch)(on);
        }
    }
}

impl Drop for SecureInput {
    fn drop(&mut self) {
        self.turn(false);
    }
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn EnableSecureEventInput() -> i32;
    fn DisableSecureEventInput() -> i32;
}

static TIMES_ON: AtomicUsize = AtomicUsize::new(0);
static TIMES_OFF: AtomicUsize = AtomicUsize::new(0);

/// macOS counts how often a program has switched it on, and wants to hear the same number of times that it is off.
fn switch(on: bool) {
    // SAFETY: both take nothing and only change a count that macOS keeps for this program.
    let (status, times) = match on {
        true => (unsafe { EnableSecureEventInput() }, &TIMES_ON),
        false => (unsafe { DisableSecureEventInput() }, &TIMES_OFF),
    };
    times.fetch_add(1, Ordering::Relaxed);
    if status != 0 {
        tracing::error!(on, status, "secure event input could not be switched");
    }
}

/// How often this program has switched it on and off. What macOS says about it counts for all programs together, so only
/// this shows whether the app has left it on.
pub fn times_switched() -> (usize, usize) {
    (
        TIMES_ON.load(Ordering::Relaxed),
        TIMES_OFF.load(Ordering::Relaxed),
    )
}
