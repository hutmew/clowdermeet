use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::InputState;
use gpui_kit::prelude::*;
use gpui_kit::{Bounds, Entity, EntityInputHandler as _, canvas, fill, point, px, size};

/// A thick line under the clause that the input method is converting. Lay it over the input.
///
/// macOS tells gpui which clause it is through the selection inside the unfinished text. The input
/// underlines all of that text alike and hides the selection, so with several clauses nobody could
/// see which one the space key changes.
pub fn clause_line(input: &Entity<InputState>) -> impl IntoElement + use<> {
    let input = input.clone();
    canvas(
        |_, _, _| {},
        move |_, _, window, cx| {
            let clause = input.update(cx, |input, cx| {
                input.marked_text_range(window, cx)?;
                let clause = input.selected_text_range(true, window, cx)?.range;
                if clause.is_empty() {
                    return None;
                }
                let text = input.text_bounds()?;
                input.bounds_for_range(clause, text, window, cx)
            });
            if let Some(clause) = clause {
                let thickness = px(2.);
                let line = Bounds::new(
                    point(clause.left(), clause.bottom() - thickness),
                    size(clause.size.width, thickness),
                );
                window.paint_quad(fill(line, cx.theme().foreground));
            }
        },
    )
    .absolute()
    .size_full()
}
