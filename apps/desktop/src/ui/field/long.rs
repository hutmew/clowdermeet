//! Two fields for longer texts: one of several lines, and one for a single line that wraps.

use gpui_kit::component::input::{Enter, Escape, InputEvent, Paste, Textarea, TextareaState};
use gpui_kit::component::{Sizable as _, Size};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, Div, Entity, EventEmitter, Focusable as _, Role, SharedString, Subscription,
    TestSupportExt as _, Window, div, px,
};

use super::{HEIGHT, State, frame, give_up_word, keep_within, labelled, letters, paste_within};
use crate::ui::choice::helper;
use crate::ui::clause::clause_line;
use crate::ui::page::problem;
use crate::ui::theme::{self, Type, Typed as _};

/// A field of several lines, with its name above it. Return begins another one. It becomes higher with its lines, and
/// from `MOST_ROWS` on they scroll in it.
pub struct LinesField {
    id: &'static str,
    name: &'static str,
    input: Entity<TextareaState>,
    /// How many characters have room in it.
    most: usize,
    /// What to know about it. It stands below the field.
    hint: SharedString,
    /// What is wrong with what stands in it.
    problem: Option<SharedString>,
    /// Nobody can type into it now.
    is_locked: bool,
    _input: Subscription,
}

const FEWEST_ROWS: usize = 5;
const MOST_ROWS: usize = 12;

/// There is something else in it now. While an input method still composes there is not.
pub struct Changed;

impl EventEmitter<Changed> for LinesField {}

impl LinesField {
    /// `most` is how many characters have room in it.
    pub fn new(
        id: &'static str,
        name: &'static str,
        hint: impl Into<SharedString>,
        most: usize,
        text: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| {
            let input = area(FEWEST_ROWS, MOST_ROWS, text, window, cx);
            let subscription =
                cx.subscribe_in(&input, window, move |_, input, event, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        input.update(cx, |input, cx| keep_within(input, most, window, cx));
                        cx.emit(Changed);
                    }
                });
            Self {
                id,
                name,
                input,
                most,
                hint: hint.into(),
                problem: None,
                is_locked: false,
                _input: subscription,
            }
        })
    }

    pub fn text(&self, cx: &App) -> SharedString {
        self.input.read(cx).value()
    }

    /// Puts something else into it, and tells nobody.
    pub fn set_text(&self, text: &str, window: &mut Window, cx: &mut App) {
        let text = SharedString::from(text.to_owned());
        self.input
            .update(cx, |input, cx| input.set_value(text, window, cx));
    }

    /// As long as what belongs into it is not known.
    pub fn lock(&mut self, is_locked: bool, cx: &mut Context<Self>) {
        self.is_locked = is_locked;
        cx.notify();
    }

    /// Stays until it is taken away again.
    pub fn show_problem(&mut self, problem: Option<SharedString>, cx: &mut Context<Self>) {
        self.problem = problem;
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        focus(&self.input, window, cx);
    }

    /// For tests.
    pub fn input(&self) -> &Entity<TextareaState> {
        &self.input
    }

    /// Such a Return only ends a word, and the input would put a line in its place.
    fn on_return(&mut self, _: &Enter, _: &mut Window, cx: &mut Context<Self>) {
        if self.input.read(cx).is_composing() {
            cx.stop_propagation();
        }
    }

    /// Such an Escape only gives up a word. Any other one belongs to what stands around the field.
    fn on_escape(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        if give_up_word(&self.input, window, cx) {
            cx.stop_propagation();
        }
    }

    fn on_paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_locked && paste_within(&self.input, self.most, window, cx) {
            cx.stop_propagation();
        }
    }
}

impl Render for LinesField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input = self.input.clone();
        let named = labelled(self.name, move |window, cx| focus(&input, window, cx));
        let state = match self.is_locked {
            true => State::Locked,
            false => State::Open,
        };
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .capture_action(cx.listener(Self::on_return))
            .capture_action(cx.listener(Self::on_escape))
            .capture_action(cx.listener(Self::on_paste))
            .child(named.child(face(self.id, self.name, &self.input, state, window, cx)))
            .children(self.problem.clone().map(|text| problem_of(self.id, text)))
            .child(hint_of(self.id, self.hint.clone()))
    }
}

/// A field for one line that can be long. It wraps, and becomes as high as it has to be. Its name is only for those who
/// do not see what stands around it.
pub struct LongLine {
    id: &'static str,
    name: &'static str,
    input: Entity<TextareaState>,
    /// How many characters have room in it.
    most: usize,
    /// What to know about it. It stands below the field.
    hint: SharedString,
    /// Above the field, because it is about what stood there before.
    problem: Option<SharedString>,
    _input: Subscription,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineEvent {
    /// There is something else in it now. While an input method still composes there is not.
    Changed,
    /// Return, unless it only ends a word.
    Send,
    /// Escape, unless it only gives up a word. Nobody around the field hears of the key.
    GiveUp,
}

impl EventEmitter<LineEvent> for LongLine {}

impl LongLine {
    /// `most` is how many characters the server takes.
    pub fn new(
        id: &'static str,
        name: &'static str,
        hint: impl Into<SharedString>,
        most: usize,
        text: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| {
            // So many letters never need so many rows.
            let input = area(1, most, text, window, cx);
            let subscription =
                cx.subscribe_in(&input, window, move |_, input, event, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        input.update(cx, |input, cx| {
                            keep_in_one_line(input, window, cx);
                            keep_within(input, most, window, cx);
                        });
                        cx.emit(LineEvent::Changed);
                    }
                });
            Self {
                id,
                name,
                input,
                most,
                hint: hint.into(),
                problem: None,
                _input: subscription,
            }
        })
    }

    pub fn text(&self, cx: &App) -> SharedString {
        self.input.read(cx).value()
    }

    /// Stays until it is taken away again.
    pub fn show_problem(&mut self, problem: Option<SharedString>, cx: &mut Context<Self>) {
        self.problem = problem;
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        focus(&self.input, window, cx);
    }

    /// For tests.
    pub fn input(&self) -> &Entity<TextareaState> {
        &self.input
    }

    /// With Shift too, as in the browser.
    fn on_return(&mut self, _: &Enter, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if !self.input.read(cx).is_composing() {
            cx.emit(LineEvent::Send);
        }
    }

    fn on_escape(&mut self, _: &Escape, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        if !give_up_word(&self.input, window, cx) {
            cx.emit(LineEvent::GiveUp);
        }
    }

    fn on_paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if paste_within(&self.input, self.most, window, cx) {
            cx.stop_propagation();
        }
    }
}

impl Render for LongLine {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .capture_action(cx.listener(Self::on_return))
            .capture_action(cx.listener(Self::on_escape))
            .capture_action(cx.listener(Self::on_paste))
            .children(self.problem.clone().map(|text| problem_of(self.id, text)))
            .child(face(
                self.id,
                self.name,
                &self.input,
                State::Open,
                window,
                cx,
            ))
            .child(hint_of(self.id, self.hint.clone()))
    }
}

/// Tab leads out of it, as everywhere else. That goes with a number of rows that can change.
fn area(
    fewest_rows: usize,
    most_rows: usize,
    text: &str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<TextareaState> {
    let text = SharedString::from(text.to_owned());
    cx.new(|cx| {
        TextareaState::new(window, cx)
            .auto_grow(fewest_rows, most_rows)
            .default_value(text)
    })
}

/// The next letter comes after what stands there.
fn focus(input: &Entity<TextareaState>, window: &mut Window, cx: &mut App) {
    input.update(cx, |input, cx| {
        let end = input.value().len();
        input.set_selected_range(end..end, cx);
        input.focus(window, cx);
    });
}

fn hint_of(id: &'static str, text: SharedString) -> impl IntoElement {
    helper(text.clone())
        .id(SharedString::from(format!("{id}-hint")))
        .role(Role::Label)
        .aria_label(text)
        .test_support()
}

fn problem_of(id: &'static str, text: SharedString) -> impl IntoElement {
    problem(SharedString::from(format!("{id}-problem")), text)
}

fn face(
    id: &'static str,
    name: &'static str,
    input: &Entity<TextareaState>,
    state: State,
    window: &Window,
    cx: &App,
) -> impl IntoElement {
    /// More room between the lines than in a field that has only one.
    const LINE: f32 = 1.7;
    let words = Type {
        line: LINE,
        ..letters(window)
    };
    let content: Div = div()
        .child(
            Textarea::new(input)
                .aria_label(name)
                .appearance(false)
                .disabled(state == State::Locked)
                // The one with the narrowest edge of its own. That counts too: 4 at each side.
                .with_size(Size::XSmall)
                .h_auto()
                .px(px(10.))
                .py(px(12.))
                .typed(words)
                .text_color(theme::TEXT),
        )
        .child(clause_line(input));
    let is_focused = input.focus_handle(cx).is_focused(window);
    frame(content, is_focused, state, window)
        .h_auto()
        .min_h(px(HEIGHT))
        .id(id)
        .test_support()
}

/// A line break that was pasted becomes a space, as in a browser.
fn keep_in_one_line(
    input: &mut TextareaState,
    window: &mut Window,
    cx: &mut Context<TextareaState>,
) {
    let text = input.value();
    if !text.contains(['\r', '\n']) || input.is_composing() {
        return;
    }
    let joined = |text: &str| text.replace("\r\n", " ").replace(['\r', '\n'], " ");
    let (before, after) = text.split_at(input.cursor());
    let (before, after) = (joined(before), joined(after));
    let cursor = before.len();
    input.set_value(before + &after, window, cx);
    input.set_selected_range(cursor..cursor, cx);
}
