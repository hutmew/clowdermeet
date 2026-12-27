//! A password field that gpui draws. Other programs can read the keys, so the app itself never has it.

use std::rc::Rc;

use clowdermeet_protocol::Password;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Entity, FocusHandle, Focusable as _, SharedString, Subscription, Window, px,
};

use super::{SecretField, SecretLook, Word, Words, without_control};

struct Drawn {
    label: SharedString,
    input: Entity<InputState>,
    _events: Subscription,
}

pub fn make(
    look: SecretLook,
    words: Words,
    window: &mut Window,
    cx: &mut App,
) -> Rc<dyn SecretField> {
    let input = cx.new(|cx| InputState::new(window, cx).masked(true));
    let events = window.subscribe(&input, cx, move |input, event, window, cx| {
        let word = match event {
            InputEvent::Change => {
                input.update(cx, |input, cx| {
                    let typed = input.value();
                    let kept = without_control(&typed);
                    if kept != typed.as_ref() {
                        input.set_value(kept.into_owned(), window, cx);
                    }
                });
                Word::Changed
            }
            InputEvent::PressEnter { .. } => Word::Send,
            InputEvent::Focus | InputEvent::Blur => return,
        };
        // Nobody listens any more if the form is gone.
        let _ = words.send(word);
    });
    Rc::new(Drawn {
        label: look.label,
        input,
        _events: events,
    })
}

impl SecretField for Drawn {
    fn render(&self, _: &mut Window, _: &mut App) -> AnyElement {
        Input::new(&self.input)
            .id(self.label.clone())
            .aria_label(self.label.clone())
            .appearance(false)
            .min_h_full()
            .px(px(14.))
            .py_0()
            .into_any_element()
    }

    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.focus_handle(cx)
    }

    fn read(&self, cx: &App) -> Password {
        Password(self.input.read(cx).value().to_string())
    }

    fn is_empty(&self, cx: &App) -> bool {
        self.input.read(cx).value().is_empty()
    }

    fn clear(&self, window: &mut Window, cx: &mut App) {
        self.input
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    fn show(&self, shown: bool, window: &mut Window, cx: &mut App) {
        self.input
            .update(cx, |input, cx| input.set_masked(!shown, window, cx));
    }
}
