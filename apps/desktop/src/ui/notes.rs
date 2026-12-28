//! What the AI participant writes down: notes, and who said what. The product has neither yet, so both
//! are on a screen only if somebody passes them in.

use std::ops::Range;

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{App, Div, Entity, Focusable as _, SharedString, Window, div, px};

use super::assistant::{Ask, OnAsk, Voice, orb_of};
use super::button::{Button, Skin};
use super::clause::clause_line;
use super::icon::{self, Icon};
use super::parts::{avatar, wave};
use super::text::spaced;
use super::theme::{self, Type, Typed as _};
use super::transcript::line::{TEXT, line, marked, moment};

#[derive(Clone, Debug, Default)]
pub struct Notes {
    pub summary: SharedString,
    /// When the summary was written, in words.
    pub written: SharedString,
    pub decisions: Vec<SharedString>,
    pub tasks: Vec<Todo>,
    /// The last question and what was answered.
    pub answer: Option<(SharedString, SharedString)>,
}

#[derive(Clone, Debug)]
pub struct Todo {
    pub text: SharedString,
    pub who: SharedString,
    pub is_done: bool,
}

/// What one person said without a break.
#[derive(Clone, Debug)]
pub struct Turn {
    pub who: SharedString,
    pub is_assistant: bool,
    /// By the clock.
    pub time: SharedString,
    pub text: SharedString,
    /// Something was decided here. A range of bytes.
    pub marked: Option<Range<usize>>,
    /// Somebody stopped the AI in the middle of it.
    pub is_cut_off: bool,
}

/// How much room there is for the lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Density {
    Normal,
    Tight,
    Tighter,
}

pub fn notes(notes: &Notes, density: Density, ask: OnAsk) -> Div {
    let [gap, heading, lines, around] = match density {
        Density::Normal => [23., 9., 7., 4.],
        Density::Tight => [16., 6., 4., 4.],
        Density::Tighter => [11., 6., 4., 2.],
    };
    let words = match density {
        Density::Tighter => Type::new(13., 400., 1.65),
        _ => Type::new(13., 400., 1.8),
    };
    let title = |icon: Icon, color, text: &'static str| {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .mb(px(heading))
            .typed(Type::new(14., 650., 1.4))
            .child(icon.view(px(18.), color))
            .child(spaced(text, px(14. * theme::HEADING_SPACING)))
    };
    let written = div()
        .ml_auto()
        .typed(Type::new(11., 450., 1.4))
        .text_color(theme::QUIET)
        .child(notes.written.clone());
    let decision = |text: &SharedString| {
        div()
            .flex()
            .items_start()
            .gap(px(9.))
            .child(
                div()
                    .flex_none()
                    .size(px(5.))
                    .mt(px(9.))
                    .mr(px(2.))
                    .ml(px(4.))
                    .rounded_full()
                    .bg(theme::QUIET),
            )
            .child(div().flex_1().min_w_0().child(text.clone()))
    };
    let task = |(at, task): (usize, &Todo)| {
        let ask = ask.clone();
        let (ink, face) = match task.is_done {
            true => (theme::QUIET, theme::GOOD),
            false => (theme::TEXT, theme::CLEAR),
        };
        let skin = Skin {
            ink,
            ink_hover: ink,
            words: Type::new(13., 400., 1.6),
            ..Skin::BARE
        };
        let name = format!("{}　{}", task.text, task.who);
        Button::new(("task", at), name, skin)
            .on(task.is_done)
            .w_full()
            .justify_start()
            .gap(px(8.))
            .py(px(around))
            .whitespace_normal()
            .child(
                div()
                    .flex_none()
                    .size(px(14.))
                    .rounded(px(4.))
                    .border(px(1.4))
                    .border_color(if task.is_done {
                        theme::GOOD
                    } else {
                        theme::QUIET
                    })
                    .bg(face),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .when(task.is_done, |text| text.line_through())
                    .child(task.text.clone()),
            )
            .child(avatar(&task.who, px(22.)))
            .on_click(move |_, window, cx| ask(Ask::Tick(at), window, cx))
    };
    div()
        .flex()
        .flex_col()
        .gap(px(gap))
        .typed(words)
        .child(
            div()
                .child(title(Icon::Sparkle, theme::ACCENT, "ライブ要約").child(written))
                .child(div().text_color(TEXT).child(notes.summary.clone())),
        )
        .child(
            div()
                .child(title(Icon::Done, theme::GOOD, "決定事項"))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(lines))
                        .text_color(TEXT)
                        .children(notes.decisions.iter().map(decision)),
                ),
        )
        .child(
            div()
                .child(title(Icon::Tasks, theme::WARN, "次のアクション"))
                .children(notes.tasks.iter().enumerate().map(task)),
        )
}

/// `voice` is what the AI is doing now: its last words move while it still speaks.
pub fn transcript(turns: &[Turn], voice: &Voice, cx: &App) -> Div {
    let assistant_speaks = matches!(voice, Voice::Speaking { .. });
    let turn = |(at, turn): (usize, &Turn)| {
        let is_last = at + 1 == turns.len();
        let speaks = is_last && (!turn.is_assistant || assistant_speaks);
        let face = match turn.is_assistant {
            true => {
                let voice = if speaks { voice } else { &Voice::Listening };
                orb_of(voice, "turn-orb", px(32.), cx)
            }
            false => avatar(&turn.who, px(32.)),
        };
        let live = speaks.then(|| wave("turn-wave", theme::ACCENT, cx));
        let time = moment(turn.time.clone()).ml(px(5.));
        line(
            face.into_any_element(),
            turn.who.clone(),
            live,
            time,
            None,
            said(turn),
        )
    };
    div()
        .flex()
        .flex_col()
        .gap(px(20.))
        .children(turns.iter().enumerate().map(turn))
}

fn said(turn: &Turn) -> Div {
    const CUT_OFF: &str = "　発言停止";
    let end = turn.text.len();
    let text = match turn.is_cut_off {
        true => format!("{}{CUT_OFF}", turn.text).into(),
        false => turn.text.clone(),
    };
    let cut_off = turn.is_cut_off.then(|| end..end + CUT_OFF.len());
    marked(text, turn.marked.iter().cloned().collect(), cut_off)
}

/// The last question with its answer, over the notes and over the transcript.
pub fn answer(question: &SharedString, name: &SharedString, answer: &SharedString) -> Div {
    div()
        .mb(px(15.))
        .px(px(13.))
        .py(px(12.))
        .rounded(theme::SMALL_RADIUS)
        .bg(theme::SOFT)
        .typed(Type::new(13., 400., 1.6))
        .child(
            div()
                .mb(px(6.))
                .typed(Type::new(13., 700., 1.6))
                .child(question.clone()),
        )
        .child(SharedString::from(format!("{name}　{answer}")))
}

/// Where a question to the AI is typed. `round` is for the grid, where the corners are softer.
pub fn question(
    input: &Entity<InputState>,
    name: &SharedString,
    round: bool,
    padding: f32,
    send: impl Fn(&mut Window, &mut App) + 'static,
    window: &Window,
    cx: &App,
) -> Div {
    let focused = input.focus_handle(cx).is_focused(window);
    let (radius, button) = if round { (15., 15.) } else { (12., 8.) };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .p(px(padding))
        .rounded(px(radius))
        .border_1()
        .border_color(if focused { theme::ACCENT } else { theme::LINE })
        .bg(theme::TINT)
        .child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .h(px(30.))
                .child(
                    Input::new(input)
                        .id("question")
                        .aria_label(format!("{name}に質問する"))
                        .appearance(false)
                        .min_h_full()
                        .px(px(5.))
                        .py_0()
                        .typed(Type::new(13., 400., 1.6))
                        .text_color(theme::TEXT),
                )
                .child(clause_line(input)),
        )
        .child(
            Button::new(
                "send",
                "質問を送る",
                Skin {
                    radius: px(button),
                    ..SEND
                },
            )
            .size(px(30.))
            .icon(Icon::Send, icon::SMALL + px(1.))
            .on_click(move |_, window, cx| send(window, cx)),
        )
}

const SEND: Skin = Skin {
    face: theme::ACTION,
    face_hover: theme::OVER,
    ink: theme::INK,
    ink_hover: theme::INK,
    ..Skin::BARE
};
