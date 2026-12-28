//! One line of what was said: who, when and what. The transcript of a recording and what an AI participant writes down
//! during a call look the same.

use std::ops::Range;

use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Bounds, Div, HighlightStyle, Pixels, Point, Rgba, SharedString, StyledText,
    TextLayout, canvas, div, fill, point, px, size,
};

use crate::ui::parts::running_time;
use crate::ui::theme::{self, Type, Typed as _};

pub const TEXT: Rgba = theme::blend(theme::TEXT, theme::QUIET, 0.88);

/// Of what was said.
pub const WORDS: Type = Type::new(13., 400., 1.75);

/// Of the name.
pub const NAME: Type = Type::new(13., 600., 1.6);

/// Between the name and what was said.
pub const BELOW_NAME: Pixels = px(4.);

/// How wide the picture is, and the space at its right.
pub const FACE: Pixels = px(32.);
pub const BESIDE_FACE: Pixels = px(10.);

/// A line with the name of whoever said it. `live` stands beside the name, and `time` after it.
pub fn line(
    face: AnyElement,
    name: SharedString,
    live: Option<AnyElement>,
    time: impl IntoElement,
    beside: Option<AnyElement>,
    said: impl IntoElement,
) -> Div {
    let head = div()
        .flex()
        .items_center()
        .gap(px(6.))
        .child(div().min_w_0().truncate().typed(NAME).child(name))
        .children(live)
        .child(time)
        .children(beside);
    div()
        .flex()
        .items_start()
        .gap(BESIDE_FACE)
        .typed(Type::new(13., 400., 1.6))
        .child(face)
        .child(
            div().flex_1().min_w_0().child(head).child(
                div()
                    .mt(BELOW_NAME)
                    .typed(WORDS)
                    .text_color(TEXT)
                    .child(said),
            ),
        )
}

/// When something was said.
pub fn moment(time: impl Into<SharedString>) -> Div {
    running_time(time, Type::new(11., 400., 1.6)).text_color(theme::QUIET)
}

/// A text with these places marked. What is `faded` is not part of what was said.
pub fn marked(text: SharedString, places: Vec<Range<usize>>, faded: Option<Range<usize>>) -> Div {
    let faded = faded.map(|faded| {
        let style = HighlightStyle {
            color: Some(theme::QUIET.into()),
            ..HighlightStyle::default()
        };
        (faded, style)
    });
    let shown = StyledText::new(text.clone()).with_highlights(faded);
    let layout = shown.layout().clone();
    let marks = (!places.is_empty()).then(|| {
        canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                for place in places {
                    for mark in marks(&layout, &text, place) {
                        window.paint_quad(fill(mark, theme::SOFT).corner_radii(px(4.)));
                    }
                }
            },
        )
        .absolute()
        .size_full()
    });
    div().relative().children(marks).child(shown)
}

/// The marked words line by line, as high as the letters and not as the line.
pub fn marks(places: &TextLayout, text: &str, marked: Range<usize>) -> Vec<Bounds<Pixels>> {
    const SIZE: Pixels = px(13.);
    let height = SIZE * 1.193;
    let above = (places.line_height() - height) / 2.;
    let mut marks: Vec<Bounds<Pixels>> = Vec::new();
    for (at, letter) in text[marked.clone()].char_indices() {
        let start = marked.start + at;
        let Some((from, to)) = letter_at(places, start..start + letter.len_utf8()) else {
            continue;
        };
        let top = from.y + above;
        match marks.last_mut().filter(|mark| mark.top() == top) {
            Some(mark) => mark.size.width = to - mark.left(),
            None => marks.push(Bounds::new(point(from.x, top), size(to - from.x, height))),
        }
    }
    marks
}

/// Where this letter begins, and how far it goes to the right. For gpui the place between two lines is the end of the
/// upper one, also when it is asked for the letter that begins the lower one.
pub fn letter_at(places: &TextLayout, letter: Range<usize>) -> Option<(Point<Pixels>, Pixels)> {
    let from = places.position_for_index(letter.start)?;
    let to = places.position_for_index(letter.end)?;
    let from = match to.y > from.y {
        true => point(places.bounds().left(), to.y),
        false => from,
    };
    Some((from, to.x))
}
