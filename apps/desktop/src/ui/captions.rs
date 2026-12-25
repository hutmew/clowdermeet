//! What is being said, over the pictures. Nothing in the product writes it down yet, so there are
//! captions only if somebody passes the words in.

use gpui_kit::prelude::*;
use gpui_kit::{Div, Pixels, SharedString, Window, container_query, div, px, relative};

use super::room::Layout;
use super::space::Space;
use super::text::spaced;
use super::theme::{self, Type, Typed as _};

#[derive(Clone, Debug, PartialEq)]
pub struct Words {
    pub name: SharedString,
    pub text: SharedString,
    /// The AI participant is heard by everybody and gets a stronger face.
    pub is_assistant: bool,
}

/// Lies over the whole stage. `above` is the share of its height that stays free under the words.
pub fn captions(words: Words, above: f32, layout: Layout, space: Space) -> impl IntoElement {
    let size = match space {
        _ if space.is_small() => 13.,
        _ if space.is_narrow() && layout == Layout::Stage => 13.,
        _ => space.across(15., 1.38, 23.).as_f32(),
    };
    let widest = if space.is_small() { 0.86 } else { 0.85 };
    let [beside, over] = match space.is_small() {
        true => [7., 4.],
        false => [12., 6.],
    };
    container_query(move |stage, window, _| {
        let room = stage.width * widest - px(2. * beside);
        let lines = wrap(&words, size, room, window);
        div().relative().size_full().child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(relative(above))
                .children(lines.into_iter().enumerate().map(|(at, line)| {
                    let name = (at == 0).then(|| part(&words.name, size, 400.));
                    let weight = if words.is_assistant { 500. } else { 400. };
                    // As high as the letters of the system font.
                    let face = size * 1.193 + 2. * over;
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .h(px(size * LINE))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .h(px(face))
                                .px(px(beside))
                                .rounded(px(7.))
                                .bg(theme::CAPTION)
                                .text_color(theme::WHITE)
                                .children(name.map(|name| name.child(part("　", size, 400.))))
                                .child(part(&line, size, weight)),
                        )
                })),
        )
    })
    .absolute()
    .inset_0()
}

const LINE: f32 = 1.95;
/// In multiples of the size.
const SPACING: f32 = 0.025;

fn part(text: &str, size: f32, weight: f32) -> Div {
    div()
        .flex()
        .flex_none()
        .typed(Type::new(size, weight, LINE))
        .child(spaced(
            SharedString::from(text.to_owned()),
            px(size * SPACING),
        ))
}

/// Cuts the words into as few lines as possible, all of about the same length. The name stands before
/// the first.
fn wrap(words: &Words, size: f32, room: Pixels, window: &Window) -> Vec<String> {
    let width = |text: &str| {
        let run = window.text_style().to_run(text.len());
        let line = window.text_system().shape_line(
            SharedString::from(text.to_owned()),
            px(size),
            &[run],
            None,
        );
        line.width + px(size * SPACING) * text.chars().count() as f32
    };
    let lead = width(&words.name) + width("　");
    let cut = |room: Pixels| {
        let mut lines = vec![String::new()];
        let mut used = lead;
        for piece in pieces(&words.text) {
            let wide = width(piece);
            if used + wide > room && used > px(0.) {
                lines.push(String::new());
                used = px(0.);
            }
            lines.last_mut().expect("never empty").push_str(piece);
            used += wide;
        }
        lines
    };
    let lines = cut(room);
    let (mut short, mut long) = (room / lines.len() as f32, room);
    for _ in 0..8 {
        let middle = (short + long) / 2.;
        match cut(middle).len() > lines.len() {
            true => short = middle,
            false => long = middle,
        }
    }
    cut(long)
}

/// What stays together on a line: a word, or a single letter with the punctuation behind it.
fn pieces(text: &str) -> Vec<&str> {
    let stays = |before: char, letter: char| {
        "、。，．？！」』）…ー".contains(letter)
            || before.is_ascii_graphic() && letter.is_ascii_graphic()
    };
    let mut pieces = Vec::new();
    let mut start = 0;
    let mut before = None;
    for (at, letter) in text.char_indices() {
        if before.is_some_and(|before| !stays(before, letter)) {
            pieces.push(&text[start..at]);
            start = at;
        }
        before = Some(letter);
    }
    pieces.push(&text[start..]);
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_neither_starts_with_punctuation_nor_splits_a_word() {
        assert_eq!(
            pieces("既存の10%に、AIで。"),
            ["既", "存", "の", "10%", "に、", "AI", "で。"]
        );
    }
}
