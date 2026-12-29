//! The field for a password. What is typed stays in it until somebody asks for it.
//!
//! The one of the system keeps the keys from other programs. gpui can draw one too, which is only for tests, pictures and
//! runs in the background. The app never falls back to that one: without the field of the system it has none, and leaves
//! logging in to the browser.

mod drawn;
pub mod input;
pub mod system;

use std::borrow::Cow;
use std::rc::Rc;

use clowdermeet_protocol::Password;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, FocusHandle, Pixels, Rgba, SharedString, Task,
    Window, div, px,
};
use objc2_foundation::NSString;
use tokio::sync::mpsc;

use super::button::{Button, Skin};
use super::field::{State, framed, letters};
use super::icon::{self, Icon};
use super::theme::{self, Typed as _};

/// One field, whoever draws it.
pub trait SecretField {
    /// The part between the borders of the field.
    fn render(&self, window: &mut Window, cx: &mut App) -> AnyElement;
    /// If this is no stop for Tab, `PasswordField` has one in front of it and passes the keyboard on.
    fn focus_handle(&self, cx: &App) -> FocusHandle;
    /// A copy. Nothing clears the memory in which the field had it, nor that of the request with which it goes out.
    fn read(&self, cx: &App) -> Password;
    fn is_empty(&self, cx: &App) -> bool;
    fn clear(&self, window: &mut Window, cx: &mut App);
    fn show(&self, shown: bool, window: &mut Window, cx: &mut App);
}

/// How passwords are typed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Secrets {
    /// Into the field of the system. What the app has.
    System,
    /// Into the one that gpui draws.
    Drawn,
    /// Not in the app at all.
    InTheBrowser,
}

pub struct SecretLook {
    /// For those who do not see it.
    pub label: SharedString,
    /// What is behind it. The field of the system needs a full colour.
    pub background: Rgba,
    pub text_size: Pixels,
}

/// What somebody does in the field. The field of the system hears of it in the middle of a call by macOS, so it only
/// passes these on, and `PasswordField` acts afterwards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Word {
    /// There is another text.
    Changed,
    /// Return.
    Send,
    /// Tab.
    Next,
    /// Shift and Tab.
    Previous,
    /// Escape.
    Leave,
}

pub type Words = mpsc::UnboundedSender<Word>;

impl Secrets {
    /// None if there is no field.
    pub fn make(
        self,
        look: SecretLook,
        words: Words,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Rc<dyn SecretField>> {
        match self {
            Self::System => system::make(look, words, window, cx),
            Self::Drawn => Some(drawn::make(look, words, window, cx)),
            Self::InTheBrowser => None,
        }
    }
}

/// Whatever was typed or pasted, without control characters and line breaks. Nobody sees those in a password, and then
/// it does not work anywhere else.
pub fn without_control(text: &str) -> Cow<'_, str> {
    let is_control =
        |letter: char| letter.is_control() || matches!(letter, '\u{2028}' | '\u{2029}');
    match text.contains(is_control) {
        true => Cow::Owned(text.replace(is_control, "")),
        false => Cow::Borrowed(text),
    }
}

/// The server counts what was typed, and also what is left when different spellings of a character are made one.
pub fn is_too_short(Password(password): &Password) -> bool {
    const SHORTEST: usize = 15;
    // In one step macOS leaves the marks of narrow kana beside their letters.
    let in_one_spelling = NSString::from_str(password)
        .decomposedStringWithCompatibilityMapping()
        .precomposedStringWithCanonicalMapping();
    let count = |text: &str| text.chars().count();
    count(password).min(count(&in_one_spelling.to_string())) < SHORTEST
}

/// A password with its label and the button that shows it. It is the same whoever draws the field.
pub struct PasswordField {
    id: &'static str,
    label: &'static str,
    /// What the button says while the password is hidden, and while it is shown.
    eye: [&'static str; 2],
    field: Rc<dyn SecretField>,
    /// The stop for Tab in front of a field that is none.
    stop: FocusHandle,
    shown: bool,
    /// Somebody wanted to go on without it.
    missing: bool,
    hints: Vec<SharedString>,
    _words: Task<()>,
}

pub enum PasswordEvent {
    Changed,
    /// Return: the form is done.
    Send,
    /// Escape, which closes a dialog.
    Leave,
}

impl EventEmitter<PasswordEvent> for PasswordField {}

impl PasswordField {
    /// None if passwords are not typed into the app. `background` is the colour of the card below the field.
    pub fn new(
        id: &'static str,
        label: &'static str,
        secrets: Secrets,
        background: Rgba,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Entity<Self>> {
        let (sender, mut words) = mpsc::unbounded_channel();
        let look = SecretLook {
            label: label.into(),
            background: theme::blend(theme::TINT, background, theme::TINT.a),
            text_size: px(letters(window).size),
        };
        let field = secrets.make(look, sender, window, cx)?;
        Some(cx.new(|cx| {
            let words = cx.spawn_in(window, async move |this, cx| {
                while let Some(word) = words.recv().await {
                    let acted = this.update_in(cx, |this: &mut Self, window, cx| {
                        this.act(word, window, cx);
                    });
                    if acted.is_err() {
                        return;
                    }
                }
            });
            Self {
                id,
                label,
                eye: ["パスワードを表示", "パスワードを隠す"],
                field,
                stop: cx.focus_handle().tab_stop(true),
                shown: false,
                missing: false,
                hints: Vec::new(),
                _words: words,
            }
        }))
    }

    /// What to know about it, below the field.
    pub fn hint(&mut self, hint: impl Into<SharedString>) {
        self.hints.push(hint.into());
    }

    /// For something secret that is no password.
    pub fn call_eye(&mut self, words: [&'static str; 2]) {
        self.eye = words;
    }

    fn act(&mut self, word: Word, window: &mut Window, cx: &mut Context<Self>) {
        let mut step = |action: &str, cx: &mut Context<Self>| {
            // From the stop the keyboard goes where Tab leads to from this place in the form.
            self.stop.focus(window, cx);
            match cx.build_action(action, None) {
                Ok(action) => window.dispatch_action(action, cx),
                Err(error) => tracing::error!(%error, "cannot go on from the password"),
            }
        };
        match word {
            Word::Changed => {
                self.missing = false;
                cx.emit(PasswordEvent::Changed);
                cx.notify();
            }
            Word::Send => cx.emit(PasswordEvent::Send),
            Word::Leave => cx.emit(PasswordEvent::Leave),
            Word::Next => step("root::Tab", cx),
            Word::Previous => step("root::TabPrev", cx),
        }
    }

    pub fn read(&self, cx: &App) -> Password {
        self.field.read(cx)
    }

    pub fn is_empty(&self, cx: &App) -> bool {
        self.field.is_empty(cx)
    }

    /// Call it after success. A wrong one stays, so that it can be corrected.
    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.clear(window, cx);
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.field.focus_handle(cx).focus(window, cx);
    }

    /// Says that it has to be filled in, and puts the keyboard there.
    pub fn refuse_empty(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.missing = true;
        self.focus(window, cx);
        cx.notify();
    }

    fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = !self.shown;
        self.field.show(self.shown, window, cx);
        cx.notify();
    }
}

impl Render for PasswordField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focus = self.field.focus_handle(cx);
        let needs_stop = !focus.tab_stop;
        if needs_stop && self.stop.is_focused(window) {
            // Not while this is being drawn.
            cx.defer_in(window, |this, window, cx| {
                if this.stop.is_focused(window) {
                    this.focus(window, cx);
                }
            });
        }
        let [show, hide] = self.eye;
        let (icon, name) = match self.shown {
            true => (Icon::NoEye, hide),
            false => (Icon::Eye, show),
        };
        let eye = Button::new(format!("{}-eye", self.id), name, Skin::QUIET)
            .tip()
            .size(px(36.))
            .icon(icon, icon::NORMAL)
            .on_click(cx.listener(|this, _, window, cx| this.toggle(window, cx)));
        let content = div()
            .relative()
            .size_full()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left_0()
                    // The eye stands here.
                    .right(px(46.))
                    .when(needs_stop, |field| field.track_focus(&self.stop))
                    .child(self.field.render(window, cx)),
            )
            .child(
                div()
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(px(5.))
                    .flex()
                    .items_center()
                    .child(eye),
            );
        let is_focused = focus.is_focused(window) || self.stop.is_focused(window);
        let to_field = self.field.clone();
        let hints = self.hints.iter().cloned();
        framed(
            self.label,
            move |window, cx| to_field.focus_handle(cx).focus(window, cx),
            content,
            is_focused,
            State::missing(self.missing),
            window,
        )
        .children((!self.hints.is_empty()).then(|| {
            div()
                .flex()
                .flex_col()
                .gap(px(5.))
                .typed(theme::HELPER)
                .text_color(theme::QUIET)
                .children(hints)
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_invisible_gets_in() {
        let pasted = "a\u{0}b\tc\r\nd\u{2028}e\u{2029}f\u{7f}g\u{85}h";
        assert_eq!(without_control(pasted), "abcdefgh");
        let typed = "correct 馬 battery　staple";
        assert!(matches!(without_control(typed), Cow::Borrowed(same) if same == typed));
    }

    #[test]
    fn a_password_is_as_long_as_its_shortest_spelling() {
        let is_too_short = |password: &str| is_too_short(&Password(password.into()));
        assert!(is_too_short("fourteen chars"));
        assert!(!is_too_short("fifteen letters"));
        // Letters of double width are one each, and so is a mark that belongs to the letter before it.
        assert!(!is_too_short(&"ａ".repeat(15)));
        assert!(is_too_short(&"ｶﾞ".repeat(14)));
        assert!(!is_too_short(&"ｶﾞ".repeat(15)));
        // This one is four letters afterwards, but what was typed counts too.
        assert!(is_too_short(&"㍿".repeat(14)) && !is_too_short(&"㍿".repeat(15)));
    }
}
