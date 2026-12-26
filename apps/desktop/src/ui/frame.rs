use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, Pixels, Size, TitlebarOptions, Window, div, px, size};

use super::theme::{BG, TitleStrip};

/// What macOS keeps for its title bar.
const HEIGHT: Pixels = px(32.);

/// The page under a strip of its own colour for the three buttons of the window.
pub struct Frame<Page> {
    page: Entity<Page>,
}

impl<Page: Render> Frame<Page> {
    pub fn new(page: Entity<Page>) -> Self {
        Self { page }
    }
}

/// What the window begins with. The lobby fits in without scrolling, whatever it has to say, and so does the
/// dashboard with a handful of meetings. The highest is `lobby-waiting-long` in `examples/views.rs`. On a screen that
/// is lower the window is as high as that has room for.
pub fn first_size() -> Size<Pixels> {
    size(px(1120.), px(1070.) + HEIGHT)
}

/// Smaller than this it cannot become.
pub fn least_size() -> Size<Pixels> {
    size(px(640.), px(480.))
}

/// How a window has to be opened that a `Frame` fills. macOS still moves the window by the strip.
pub fn titlebar(title: &'static str) -> TitlebarOptions {
    TitlebarOptions {
        title: Some(title.into()),
        appears_transparent: true,
        ..Default::default()
    }
}

impl<Page: Render> Render for Frame<Page> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // In full screen macOS shows its title bar only when the pointer is at the top.
        let strip = if window.is_fullscreen() {
            px(0.)
        } else {
            HEIGHT
        };
        if cx
            .try_global::<TitleStrip>()
            .is_none_or(|known| known.0 != strip)
        {
            cx.set_global(TitleStrip(strip));
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(BG)
            .child(div().flex_none().h(strip))
            .child(div().flex_1().min_h_0().child(self.page.clone()))
    }
}
