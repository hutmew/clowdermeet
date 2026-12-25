//! A text input with its name above it.

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Div, Entity, Focusable as _, MouseButton, Role, TestSupportExt as _, Window, deferred,
    div, px,
};

use super::button::ring;
use super::clause::clause_line;
use super::theme::{self, Typed as _};

const HEIGHT: f32 = 46.4;

/// `missing` says that it has to be filled in first.
pub fn field(
    id: &'static str,
    name: &'static str,
    input: &Entity<InputState>,
    missing: bool,
    window: &Window,
    cx: &App,
) -> Div {
    let focused = input.focus_handle(cx).is_focused(window);
    // The words of a small window are larger here, as in the browser.
    let size = if window.viewport_size().width <= px(655.) {
        16.
    } else {
        14.
    };
    let words = theme::Type {
        size,
        ..theme::BODY
    };
    let to_input = input.clone();
    let line = if focused { theme::ACCENT } else { theme::LINE };
    div()
        .flex()
        .flex_col()
        .gap(px(7.))
        .child(div().typed(theme::LABEL).child(name).on_mouse_down(
            MouseButton::Left,
            move |_, window, cx| {
                to_input.update(cx, |input, cx| input.focus(window, cx));
                window.prevent_default();
            },
        ))
        .child(
            div()
                .relative()
                .h(px(
                    HEIGHT + words.line_height().as_f32() - theme::BODY.line_height().as_f32()
                ))
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(theme::SMALL_RADIUS)
                        .border_1()
                        .border_color(line)
                        .bg(theme::TINT),
                )
                .when(focused, |this| {
                    this.child(ring(px(0.), px(3.), theme::SMALL_RADIUS, theme::SOFT))
                })
                .child(
                    div()
                        .relative()
                        .size_full()
                        .overflow_hidden()
                        .child(
                            Input::new(input)
                                .id(id)
                                .aria_label(name)
                                .appearance(false)
                                // Its own `h` is for several lines only.
                                .min_h_full()
                                .px(px(14.))
                                .py_0()
                                .typed(words)
                                .text_color(theme::TEXT),
                        )
                        .child(clause_line(input)),
                )
                .when(missing, |this| this.child(deferred(missing_hint()))),
        )
}

/// Browsers have such a bubble of their own for a required input.
fn missing_hint() -> impl IntoElement {
    const WORDS: &str = "入力してください。";
    div()
        .id("missing")
        .role(Role::Alert)
        .aria_label(WORDS)
        .test_support()
        .absolute()
        .top(px(HEIGHT + 8.))
        .left(px(14.))
        .px(px(12.))
        .py(px(7.))
        .rounded(theme::SMALL_RADIUS)
        .border_1()
        .border_color(theme::LINE)
        .bg(theme::PAPER)
        .shadow(theme::shadow())
        .typed(theme::TOAST)
        .child(WORDS)
}
