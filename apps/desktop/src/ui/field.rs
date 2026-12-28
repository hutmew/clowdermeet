//! Text inputs with their names above them. This file has the one for a single line, and `long.rs` those for longer
//! texts.

mod long;

use gpui_kit::base::input::{InputBaseState, InputModeKind};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, Div, Entity, EntityInputHandler as _, Focusable as _, MouseButton, Pixels, Role,
    SharedString, TestSupportExt as _, Window, deferred, div, px,
};

use super::button::{Button, Skin, ring};
use super::clause::clause_line;
use super::icon::{self, Icon};
use super::theme::{self, Typed as _};
use super::words::copy as copy_what;

pub use long::{Changed, LineEvent, LinesField, LongLine};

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
    labelled(name, move |window, cx| {
        to_input.update(cx, |input, cx| input.focus(window, cx));
    })
    .child(face(id, name.into(), input, state, window, cx))
}

/// The same without its name in sight, for a place where everybody sees what belongs there. `name` is for those who do
/// not.
pub fn unlabelled(
    id: &'static str,
    name: &'static str,
    input: &Entity<InputState>,
    state: State,
    window: &Window,
    cx: &App,
) -> Div {
    face(id, name.into(), input, state, window, cx)
}

/// A field to look for something in what stands below it.
pub fn search_field(
    id: &'static str,
    name: &'static str,
    input: &Entity<InputState>,
    window: &Window,
    cx: &App,
) -> Div {
    let glass = div()
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(13.))
        .flex()
        .items_center()
        .child(Icon::Search.view(icon::SMALL, theme::QUIET));
    face_from(px(38.), id, name.into(), input, State::Open, window, cx).child(glass)
}

/// The same for something else that takes what is typed.
pub fn framed(
    name: &'static str,
    focus: impl Fn(&mut Window, &mut App) + 'static,
    content: impl IntoElement,
    is_focused: bool,
    state: State,
    window: &Window,
) -> Div {
    labelled(name, focus).child(frame(content, is_focused, state, window))
}

fn labelled(name: &'static str, focus: impl Fn(&mut Window, &mut App) + 'static) -> Div {
    let label = div().typed(theme::LABEL).child(name).on_mouse_down(
        MouseButton::Left,
        move |_, window, cx| {
            focus(window, cx);
            window.prevent_default();
        },
    );
    div().flex().flex_col().gap(px(7.)).child(label)
}

/// A link to pass on, with the button that copies it.
pub fn link_field(
    id: &'static str,
    name: impl Into<SharedString>,
    input: &Entity<InputState>,
    copy: impl Fn(&mut Window, &mut App) + 'static,
    window: &Window,
    cx: &App,
) -> Div {
    let to_input = input.clone();
    let name = name.into();
    div()
        .flex()
        .flex_col()
        .gap(px(8.))
        .child(div().typed(theme::PART).child(name.clone()))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(7.))
                .child(
                    face(id, name.clone(), input, State::Shown, window, cx)
                        .flex_1()
                        .min_w_0(),
                )
                .child(
                    Button::new("copy-link", copy_what(&name), Skin::NORMAL)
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
    name: SharedString,
    input: &Entity<InputState>,
    state: State,
    window: &Window,
    cx: &App,
) -> Div {
    face_from(px(14.), id, name, input, state, window, cx)
}

/// The same, with what is typed so far from its left edge.
fn face_from(
    left: Pixels,
    id: &'static str,
    name: SharedString,
    input: &Entity<InputState>,
    state: State,
    window: &Window,
    cx: &App,
) -> Div {
    let ink = match state {
        State::Locked => theme::QUIET,
        _ => theme::TEXT,
    };
    let content = div()
        .size_full()
        .child(
            Input::new(input)
                .id(id)
                .aria_label(name)
                .appearance(false)
                .readonly(matches!(state, State::Locked | State::Shown))
                // Its own `h` is for several lines only.
                .min_h_full()
                .pl(left)
                .pr(px(14.))
                .py_0()
                .typed(letters_in(state, window))
                .text_color(ink),
        )
        .child(clause_line(input));
    let is_focused = input.focus_handle(cx).is_focused(window);
    frame(content, is_focused, state, window)
}

/// What is typed. In a small window it is larger, as in the browser.
pub fn letters(window: &Window) -> theme::Type {
    letters_in(State::Open, window)
}

fn letters_in(state: State, window: &Window) -> theme::Type {
    let is_small = window.viewport_size().width <= px(655.);
    let size = match state {
        _ if !is_small => 14.,
        // Nobody types here, and so more of a link is in sight.
        State::Shown => 12.,
        _ => 16.,
    };
    theme::Type {
        size,
        ..theme::BODY
    }
}

/// The borders, with a ring around whatever has the keyboard.
fn frame(content: impl IntoElement, is_focused: bool, state: State, window: &Window) -> Div {
    let words = letters_in(state, window);
    let line = if is_focused {
        theme::ACCENT
    } else {
        theme::LINE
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
        .when(is_focused, |this| {
            this.child(ring(px(0.), px(3.), theme::SMALL_RADIUS, theme::SOFT))
        })
        .child(
            div()
                .relative()
                .size_full()
                .overflow_hidden()
                .typed(words)
                .child(content),
        )
        .when(state == State::Missing, |this| {
            this.child(deferred(missing_hint()))
        })
}

/// Like `maxlength` in the browser: whatever was typed or pasted beyond it is cut off at its end, and the text around
/// it stays. Belongs on every `InputEvent::Change`. None comes while an input method still composes, so what is
/// unfinished may be longer.
pub fn keep_within<Kind: InputModeKind>(
    input: &mut InputBaseState<Kind>,
    most_chars: usize,
    window: &mut Window,
    cx: &mut Context<InputBaseState<Kind>>,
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

/// Pastes only as much as `keep_within` would leave, because a field takes many seconds for a text that is as long as a
/// book. False if all of it has room: then the field does it by itself.
pub fn paste_within<Kind: InputModeKind>(
    input: &Entity<InputBaseState<Kind>>,
    most_chars: usize,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let copied = cx.read_from_clipboard().and_then(|copied| copied.text());
    let field = input.read(cx);
    let Some(copied) = copied.filter(|_| !field.is_composing()) else {
        return false;
    };
    let stays = field.value().chars().count() - field.selected_value().chars().count();
    let fits = first_chars(&copied, most_chars.saturating_sub(stays));
    let is_cut = fits.len() < copied.len();
    if is_cut {
        input.update(cx, |input, cx| input.replace(fits, window, cx));
    }
    is_cut
}

/// What Escape does while an input method still composes: the word goes, as in the browser, and nothing of it counts as
/// typed. False if there is none, and then the key is for something else.
pub fn give_up_word<Kind: InputModeKind>(
    input: &Entity<InputBaseState<Kind>>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let is_composing = input.read(cx).is_composing();
    if is_composing {
        input.update(cx, |input, cx| {
            input.replace_and_mark_text_in_range(None, "", None, window, cx);
        });
    }
    is_composing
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
