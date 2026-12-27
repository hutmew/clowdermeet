use std::time::Instant;

use gpui_kit::prelude::*;
use gpui_kit::{Context, ObjectFit, Task, Window, canvas, div, surface};

use super::theme;
use crate::call::{Picture, VideoFeed};

/// Shows the newest picture of one person, and nothing before the first. It is a view of its own, so
/// that a new picture does not have to go through the room.
pub struct VideoTile {
    feed: VideoFeed,
    picture: Option<Picture>,
    last_painted: Option<(u64, Instant)>,
    _pictures: Task<()>,
}

impl VideoTile {
    pub fn new(feed: VideoFeed, cx: &mut Context<Self>) -> Self {
        let mut pictures = feed.pictures.clone();
        let picture = pictures.borrow_and_update().clone();
        let updates = cx.spawn(async move |this, cx| {
            while pictures.changed().await.is_ok() {
                let picture = pictures.borrow_and_update().clone();
                let Ok(()) = this.update(cx, |this, cx| {
                    this.picture = picture;
                    cx.notify();
                }) else {
                    return;
                };
            }
        });
        Self {
            feed,
            picture,
            last_painted: None,
            _pictures: updates,
        }
    }

    /// The window may paint the same picture several times. Only the first time counts.
    fn painted(&mut self, number: u64) {
        let now = Instant::now();
        let (last, at) = self.last_painted.unwrap_or((number - 1, now));
        if number > last {
            self.feed
                .meter
                .painted(number - last - 1, now.duration_since(at));
            self.last_painted = Some((number, now));
        }
    }
}

impl Render for VideoTile {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tile = cx.entity();
        // A camera fills its place, and what does not fit is cut off.
        let fit = match self.feed.is_screen {
            true => ObjectFit::Contain,
            false => ObjectFit::Cover,
        };
        div()
            .size_full()
            .children(self.picture.as_ref().map(|picture| {
                let number = picture.number;
                div()
                    .size_full()
                    .overflow_hidden()
                    .bg(theme::PAPER)
                    .child(
                        surface(picture.pixels.for_drawing())
                            .object_fit(fit)
                            .size_full(),
                    )
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |place, _, window, cx| {
                                let scale = window.scale_factor();
                                let size = place.size.map(|side| (f32::from(side) * scale) as u32);
                                tile.update(cx, |tile, _| {
                                    tile.painted(number);
                                    tile.feed.meter.seen(size.width, size.height);
                                });
                            },
                        )
                        .absolute()
                        .inset_0(),
                    )
            }))
    }
}
