//! What the pages outside a call stand on: a glow and a bundle of fine lines across the whole page.
//!
//! gpui draws neither radial gradients nor masks nor what is behind a frosted pane. So the picture is
//! drawn once as an SVG and then only stretched: everything in it grows with the page anyway.

use std::cell::Cell;
use std::fmt::Write as _;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use gpui_kit::{
    App, Bounds, Canvas, Corners, DevicePixels, Pixels, RenderImage, SvgRenderer, SvgSize, canvas,
    size,
};

/// Where the page is, for the panes that let it show through.
pub type Place = Rc<Cell<Bounds<Pixels>>>;

struct Pictures {
    sharp: Arc<RenderImage>,
    blurred: Arc<RenderImage>,
    glow: Arc<RenderImage>,
}

/// Which of the two backdrops a page has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Behind {
    /// Behind a title and one form.
    Lines,
    /// Behind a page with more on it, which the lines would disturb.
    Glow,
}

/// Lay it under a page, over the whole of it.
pub fn backdrop(place: &Place, behind: Behind) -> Canvas<()> {
    let place = place.clone();
    canvas(
        move |bounds, _, _| place.set(bounds),
        move |bounds, _, window, cx| {
            if let Some(pictures) = pictures(&cx.svg_renderer()) {
                let picture = match behind {
                    Behind::Lines => pictures.sharp.clone(),
                    Behind::Glow => pictures.glow.clone(),
                };
                let _ = window.paint_image(bounds, bounds, Corners::default(), picture, 0, false);
            }
        },
    )
}

/// The page as it shows through a frosted pane. Lay it under the colour of the pane.
pub fn frosted(place: &Place, radius: Pixels) -> Canvas<()> {
    let place = place.clone();
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            if let Some(pictures) = pictures(&cx.svg_renderer()) {
                let picture = pictures.blurred.clone();
                let corners = Corners::all(radius);
                let _ = window.paint_image(bounds, place.get(), corners, picture, 0, false);
            }
        },
    )
}

/// Starts to draw it, so that the first page does not have to wait for all of it.
pub fn prepare(cx: &App) {
    let renderer = cx.svg_renderer();
    cx.background_executor()
        .spawn(async move {
            pictures(&renderer);
        })
        .detach();
}

/// Whoever comes while it is being drawn waits for it.
fn pictures(renderer: &SvgRenderer) -> Option<&'static Pictures> {
    static PICTURES: OnceLock<Option<Pictures>> = OnceLock::new();
    PICTURES
        .get_or_init(|| {
            let draw = |width: i32, blur: f32, behind: Behind| {
                let picture = renderer.parse_svg(source(blur, behind).as_bytes())?;
                let height = width * 5 / 8;
                let size = size(DevicePixels(width), DevicePixels(height));
                renderer.render_parsed(&picture, SvgSize::ExactSize(size))
            };
            // Sharp enough for a page of 1440 points, and what is blurred has no detail to lose.
            let pictures = draw(2880, 0., Behind::Lines).and_then(|sharp| {
                let blurred = draw(288, 20., Behind::Lines)?;
                let glow = draw(1440, 0., Behind::Glow)?;
                Ok(Pictures {
                    sharp,
                    blurred,
                    glow,
                })
            });
            match pictures {
                Ok(pictures) => Some(pictures),
                Err(error) => {
                    tracing::warn!(%error, "the backdrop could not be drawn");
                    None
                }
            }
        })
        .as_ref()
}

/// A page of 1440 by 900 points. `blur` is in points too.
fn source(blur: f32, behind: Behind) -> String {
    let mut lines = String::new();
    let count = match behind {
        Behind::Lines => 42,
        Behind::Glow => 0,
    };
    for i in 0..count {
        let i = i as f32;
        let (start, crest, valley, end) = (120. + i * 1.5, 6. + i * 4., 170. + i, 29. + i * 4.);
        let _ = write!(
            lines,
            r#"<path d="M-2 {start} Q70 {crest} 128 {valley} T270 146 T400 198 T525 {end}"/>"#
        );
    }
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="1440" height="900" viewBox="0 0 1440 900">
<defs>
<radialGradient id="glow" cx=".5" cy=".5" r=".7071">
<stop offset="0" stop-color="#1b3149"/><stop offset=".68" stop-color="#1b3149" stop-opacity="0"/>
</radialGradient>
<linearGradient id="wave" x2="1" y2=".45">
<stop stop-color="#ffba82"/><stop offset=".52" stop-color="#804b43"/><stop offset="1" stop-color="#ffbd87"/>
</linearGradient>
<linearGradient id="fade" x2="0" y2="1">
<stop stop-color="#fff" stop-opacity="0"/><stop offset=".38" stop-color="#fff"/>
<stop offset=".67" stop-color="#fff"/><stop offset="1" stop-color="#fff" stop-opacity="0"/>
</linearGradient>
<mask id="middle" maskUnits="userSpaceOnUse" x="0" y="0" width="1440" height="900">
<rect width="1440" height="900" fill="url(#fade)"/>
</mask>
<filter id="blur" filterUnits="userSpaceOnUse" x="0" y="0" width="1440" height="900">
<feGaussianBlur stdDeviation="{blur}"/>
</filter>
</defs>
<rect width="1440" height="900" fill="#080f18"/>
<rect width="1440" height="900" fill="url(#glow)"/>
<g mask="url(#middle)" opacity=".58"{filter}>
<g transform="scale(2.88 3)" fill="none" stroke="url(#wave)" stroke-width=".95">{lines}</g>
</g>
</svg>"##,
        filter = if blur > 0. {
            r##" filter="url(#blur)""##
        } else {
            ""
        },
    )
}
