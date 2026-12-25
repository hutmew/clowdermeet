use gpui_kit::{
    App, Bounds, Element, ElementId, GlobalElementId, InspectorElementId, LayoutId, Pixels,
    ShapedLine, SharedString, Style, Window, point, px, size,
};

/// One line with space between its letters, which gpui's own text cannot have. It never wraps.
///
/// It takes size, weight and colour from the elements around it, as all text does.
pub fn spaced(text: impl Into<SharedString>, spacing: Pixels) -> Spaced {
    Spaced {
        text: text.into(),
        spacing,
    }
}

pub struct Spaced {
    text: SharedString,
    spacing: Pixels,
}

impl Element for Spaced {
    type RequestLayoutState = ShapedLine;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ShapedLine) {
        let style = window.text_style();
        let rem = window.rem_size();
        let line = window.text_system().shape_line(
            self.text.clone(),
            style.font_size.to_pixels(rem),
            &[style.to_run(self.text.len())],
            None,
        );
        // As in a browser, the last letter has its space too.
        let letters = line.runs.iter().flat_map(|run| run.glyphs.iter()).count();
        let mut layout = Style {
            flex_shrink: 0.,
            ..Style::default()
        };
        layout.size = size(
            (line.width + self.spacing * letters as f32).into(),
            style.line_height_in_pixels(rem).into(),
        );
        (window.request_layout(layout, [], cx), line)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut ShapedLine,
        _: &mut Window,
        _: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        line: &mut ShapedLine,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        let color = window.text_style().color;
        let baseline = (bounds.size.height - line.ascent - line.descent) / 2. + line.ascent;
        let mut shift = px(0.);
        for run in &line.runs {
            for glyph in run.glyphs.iter() {
                let origin =
                    bounds.origin + point(glyph.position.x + shift, baseline + glyph.position.y);
                // A letter that cannot be drawn must not take the others with it.
                let _ = window.paint_glyph(origin, run.font_id, glyph.id, line.font_size, color);
                shift += self.spacing;
            }
        }
    }
}
