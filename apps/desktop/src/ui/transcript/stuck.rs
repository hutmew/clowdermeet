//! Something that stays in sight at the upper edge of whatever scrolls around it, while the rest passes below.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, AvailableSpace, Pixels, canvas, point, px, size};

/// Its place, from one picture to the next.
#[derive(Clone, Default)]
pub struct Stuck {
    /// Where it stands as long as nobody has scrolled, as far down as its room begins.
    top: Rc<Cell<Pixels>>,
    height: Rc<Cell<Pixels>>,
}

/// Before the first picture.
const LIKELY: Pixels = px(107.);

impl Stuck {
    /// So much of what scrolls is below it.
    pub fn covers(&self) -> Pixels {
        self.height.get()
    }

    /// Nothing is stuck any more.
    pub fn clear(&self) {
        self.height.set(px(0.));
    }

    /// The room that it takes where it belongs.
    pub fn room(&self) -> impl IntoElement + use<> {
        if self.height.get() == px(0.) {
            self.height.set(LIKELY);
        }
        let top = self.top.clone();
        canvas(move |bounds, _, _| top.set(bounds.top()), |_, (), _, _| {}).h(self.height.get())
    }

    /// `what` itself. Lay it last into the thing in which it moves, so that it is above everything else there. It is so
    /// much wider at each side.
    pub fn show(&self, what: AnyElement, wider: Pixels) -> impl IntoElement + use<> {
        let Self { top, height } = self.clone();
        canvas(
            move |around, window, cx| {
                let mut what = what;
                let room = size(
                    AvailableSpace::Definite(around.size.width),
                    AvailableSpace::MinContent,
                );
                let now = what.layout_as_root(room, window, cx).height;
                if height.replace(now) != now {
                    window.request_animation_frame();
                }
                let seen = window.content_mask().bounds.top();
                let last = around.bottom() - now;
                let top = top.get().max(seen).min(last.max(top.get()));
                what.prepaint_at(point(around.left(), top), window, cx);
                what
            },
            |_, mut what, window, cx| what.paint(window, cx),
        )
        .absolute()
        .top_0()
        .bottom_0()
        .left(-wider)
        .right(-wider)
    }
}
