use gpui_kit::base::input::{InputBaseState, InputModeKind};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::*;
use gpui_kit::{
    Bounds, Context, Entity, EntityInputHandler as _, Pixels, Window, canvas, fill, point, px, size,
};

/// A thick line under the clause that the input method is converting. Lay it over the input.
///
/// macOS tells gpui which clause it is through the selection inside the unfinished text. The input
/// underlines all of that text alike and hides the selection, so with several clauses nobody could
/// see which one the space key changes.
pub fn clause_line<Kind: InputModeKind>(
    input: &Entity<InputBaseState<Kind>>,
) -> impl IntoElement + use<Kind> {
    let input = input.clone();
    canvas(
        |_, _, _| {},
        move |_, _, window, cx| {
            let rows = input.update(cx, |input, cx| rows_of_the_clause(input, window, cx));
            for row in rows.unwrap_or_default() {
                let thickness = px(2.);
                let line = Bounds::new(
                    point(row.left(), row.bottom() - thickness),
                    size(row.size.width, thickness),
                );
                window.paint_quad(fill(line, cx.theme().foreground));
            }
        },
    )
    .absolute()
    .size_full()
}

/// Where it stands. There are several places if it goes on in the next row of a field that wraps.
fn rows_of_the_clause<Kind: InputModeKind>(
    input: &mut InputBaseState<Kind>,
    window: &mut Window,
    cx: &mut Context<InputBaseState<Kind>>,
) -> Option<Vec<Bounds<Pixels>>> {
    input.marked_text_range(window, cx)?;
    let clause = input.selected_text_range(true, window, cx)?.range;
    let text = input.text_bounds()?;
    // Before each letter, and after the last one.
    let mut places = Vec::new();
    let mut at = 0;
    for letter in input.value().chars() {
        if clause.contains(&at) {
            places.push(at);
        }
        at += letter.len_utf16();
    }
    let mut rows: Vec<Bounds<Pixels>> = Vec::new();
    // How wide the last letter was.
    let mut letter = text.size.width;
    for place in places.into_iter().chain([clause.end]) {
        let here = input.bounds_for_range(place..place, text, window, cx)?;
        match rows.last_mut().filter(|row| row.top() == here.top()) {
            Some(row) => {
                letter = here.left() - row.right();
                row.size.width += letter;
            }
            None => {
                // Nothing says how far the last letter in a row reaches. Most are as wide as the one before.
                if let Some(row) = rows.last_mut() {
                    let end = (row.right() + letter).min(text.right());
                    row.size.width = end - row.left();
                }
                rows.push(Bounds::new(here.origin, size(px(0.), here.size.height)));
            }
        }
    }
    rows.retain(|row| row.size.width > px(0.));
    Some(rows)
}
