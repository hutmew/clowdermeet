//! Texts with something at their end that stands in the last line as if it were a word: when it was said, or that somebody
//! has corrected it. gpui wraps nothing but text around text.

use std::ops::Range;

use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, AvailableSpace, Div, Font, Pixels, SharedString, StyledText, TextRun, Window,
    canvas, div, fill, point, px, size,
};

use super::line::{TEXT, WORDS, letter_at, marks};
use crate::ui::theme::{self, Type, Typed as _};

/// Keeps a place in a text. No line breaks between two of them.
const ROOM: &str = "\u{a0}";

/// The spaces that are as wide as this in a text of 13, with one before them where the line may break.
pub fn room_for(width: Pixels, window: &Window) -> String {
    let one = width_of(ROOM, WORDS, window).max(px(1.));
    let count = (width / one).ceil() as usize;
    format!(" {}", ROOM.repeat(count))
}

/// How much room these words need in one line.
pub fn width_of(text: &str, words: Type, window: &Window) -> Pixels {
    let text = SharedString::from(text.to_owned());
    let run = run(text.len(), theme::font(words.weight));
    window
        .text_system()
        .shape_line(text, px(words.size), &[run], None)
        .width
}

fn run(len: usize, font: Font) -> TextRun {
    TextRun {
        len,
        font,
        color: TEXT.into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    }
}

/// `text` ends with what `room_for` has given for `end`, which begins there: at that index. These places are marked,
/// and what is `bold` is at its beginning.
pub fn flow(
    text: SharedString,
    bold: usize,
    places: Vec<Range<usize>>,
    end: Option<(usize, AnyElement)>,
) -> Div {
    let runs = [
        run(bold, theme::font(700.)),
        run(text.len() - bold, theme::font(WORDS.weight)),
    ];
    let shown = StyledText::new(text.clone())
        .with_runs(runs.into_iter().filter(|run| run.len > 0).collect());
    let layout = shown.layout().clone();
    let marked = (!places.is_empty()).then(|| {
        let layout = layout.clone();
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
    let end = end.map(|(at, mut end)| {
        canvas(
            move |bounds, window, cx| {
                let place = letter_at(&layout, at..at + ROOM.len());
                let place = place.map_or(bounds.origin, |(from, _)| from);
                let whole = AvailableSpace::MaxContent;
                let height = end.layout_as_root(size(whole, whole), window, cx).height;
                let above = (layout.line_height() - height) / 2.;
                end.prepaint_at(point(place.x, place.y + above), window, cx);
                end
            },
            |_, mut end, window, cx| end.paint(window, cx),
        )
        .absolute()
        .size_full()
    });
    div()
        .relative()
        .typed(WORDS)
        .text_color(TEXT)
        .children(marked)
        .child(shown)
        .children(end)
}
