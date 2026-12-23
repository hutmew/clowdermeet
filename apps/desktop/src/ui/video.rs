use std::time::Instant;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::*;
use gpui_kit::{Context, SharedString, Task, Window, canvas, div, surface};

use crate::call::{Picture, VideoFeed};

/// Shows the newest picture of one person. It is a view of its own, so that a new picture does not
/// have to go through the room.
pub struct VideoTile {
    name: SharedString,
    feed: VideoFeed,
    picture: Option<Picture>,
    last_painted: Option<(u64, Instant)>,
    _pictures: Task<()>,
}

impl VideoTile {
    pub fn new(name: String, feed: VideoFeed, cx: &mut Context<Self>) -> Self {
        let mut pictures = feed.pictures.clone();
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
            name: name.into(),
            feed,
            picture: None,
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
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(gpui_kit::black())
            .children(self.picture.as_ref().map(|picture| {
                let number = picture.number;
                div()
                    .size_full()
                    .child(surface(picture.pixels.for_drawing()).size_full())
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |_, _, _, cx| tile.update(cx, |tile, _| tile.painted(number)),
                        )
                        .absolute()
                        .size_0(),
                    )
            }))
            .child(
                div()
                    .absolute()
                    .bottom_2()
                    .left_2()
                    .px_2()
                    .py_1()
                    .rounded(cx.theme().radius)
                    .bg(gpui_kit::black().opacity(0.6))
                    .text_color(gpui_kit::white())
                    .text_sm()
                    .child(self.name.clone()),
            )
    }
}
