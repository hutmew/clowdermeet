//! A text input with its name above it.

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, Div, Entity, Focusable as _, MouseButton, Role, TestSupportExt as _, Window,
    deferred, div, px,
};

use super::button::{Button, Skin, ring};
use super::clause::clause_line;
use super::icon::{self, Icon};
use super::theme::{self, Typed as _};

pub const HEIGHT: f32 = 46.4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Open,
    /// It has to be filled in first.
    Missing,
    /// It cannot be changed now.
    Locked,
    /// It is only there to be read and copied.
    Shown,
}

impl State {
    pub fn missing(missing: bool) -> Self {
        match missing {
            true => Self::Missing,
            false => Self::Open,
        }
    }
}

pub fn field(
    id: &'static str,
    name: &'static str,
    input: &Entity<InputState>,
    state: State,
    window: &Window,
    cx: &App,
) -> Div {
    let to_input = input.clone();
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
        .child(face(id, name, input, state, window, cx))
}

/// A link to pass on, with the button that copies it.
pub fn link_field(
    id: &'static str,
    name: &'static str,
    input: &Entity<InputState>,
    copy: impl Fn(&mut Window, &mut App) + 'static,
    window: &Window,
    cx: &App,
) -> Div {
    let to_input = input.clone();
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(div().typed(theme::PART).child(name))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(7.))
                .child(
                    face(id, name, input, State::Shown, window, cx)
                        .flex_1()
                        .min_w_0(),
                )
                .child(
                    Button::new("copy-link", format!("{name}をコピー"), Skin::NORMAL)
                        .min_h(px(HEIGHT))
                        .px(px(11.))
                        .icon(Icon::Copy, icon::SMALL)
                        .child("コピー")
                        .on_click(move |_, window, cx| {
                            // Shows what is copied.
                            to_input.update(cx, |input, cx| {
                                input.focus(window, cx);
                                input.select_all(window, cx);
                            });
                            copy(window, cx);
                        }),
                ),
        )
}

/// The input without its name.
fn face(
    id: &'static str,
    name: &'static str,
    input: &Entity<InputState>,
    state: State,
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
    let line = if focused { theme::ACCENT } else { theme::LINE };
    let ink = match state {
        State::Locked => theme::QUIET,
        _ => theme::TEXT,
    };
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
                        .readonly(matches!(state, State::Locked | State::Shown))
                        // Its own `h` is for several lines only.
                        .min_h_full()
                        .px(px(14.))
                        .py_0()
                        .typed(words)
                        .text_color(ink),
                )
                .child(clause_line(input)),
        )
        .when(state == State::Missing, |this| {
            this.child(deferred(missing_hint()))
        })
}

/// Like `maxlength` in the browser: whatever was typed or pasted beyond it is cut off at its end, and the text around
/// it stays. Belongs on every `InputEvent::Change`. None comes while an input method still composes, so what is
/// unfinished may be longer.
pub fn keep_within(
    input: &mut InputState,
    most_chars: usize,
    window: &mut Window,
    cx: &mut Context<InputState>,
) {
    let text = input.value();
    let excess = text.chars().count().saturating_sub(most_chars);
    if excess == 0 || input.is_composing() {
        return;
    }
    let (before, after) = text.split_at(input.cursor());
    let kept = before.chars().count().saturating_sub(excess);
    let cursor = before.char_indices().nth(kept).map_or(0, |(at, _)| at);
    let text = [&before[..cursor], after].concat();
    input.set_value(first_chars(&text, most_chars), window, cx);
    input.set_selected_range(cursor..cursor, cx);
}

pub fn first_chars(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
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
