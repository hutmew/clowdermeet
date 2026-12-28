//! Small pieces that several screens share.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::{
    Animation, AnimationExt as _, AnyElement, App, Div, ElementId, Font, FontFeatures, Pixels,
    Rgba, SharedString, div, ease_in_out, px,
};

use super::button::{Button, Skin};
use super::icon::{self, Icon};
use super::text::spaced;
use super::theme::{self, Type, Typed as _};
use super::words;

/// The way to the first page, on every page. `shown` is `brand`, or its mark alone.
pub fn home(shown: impl IntoElement) -> Button {
    Button::new("brand", words::TO_HOME, PLAIN).child(shown)
}

/// Looks as if it were no button.
const PLAIN: Skin = Skin {
    face_hover: theme::CLEAR,
    ..Skin::BARE
};

/// The mark and the name. `mark` is the size of the one, `words` of the other.
pub fn brand(mark: Pixels, words: f32) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(9.))
        // The design asks for 720. The static faces of the system font are 700 and 800.
        .typed(Type::new(words, 700., 1.))
        .child(Icon::Brand.view(mark, theme::ACCENT))
        .child(spaced("clowdermeet", px(-0.6)))
}

/// The few words over a heading that say where one is.
pub fn eyebrow(icon: Icon, text: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .typed(theme::EYEBROW)
        .text_color(theme::ACCENT)
        .child(icon.view(px(17.), theme::ACCENT))
        .child(spaced(text, theme::EYEBROW_SPACING))
}

/// A role, or what something is.
pub fn tag(text: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .px(px(7.))
        .py(px(3.))
        .rounded(px(6.))
        .bg(theme::SOFT)
        .typed(theme::TAG)
        .text_color(theme::ACCENT)
        .child(text.into())
}

/// The same for something that goes on right now.
pub fn live_tag(text: impl Into<SharedString>) -> Div {
    let light = div()
        .flex_none()
        .size(px(6.))
        .rounded_full()
        .bg(theme::ACCENT);
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .px(px(7.))
        .py(px(3.))
        .rounded(px(6.))
        .bg(theme::SOFT)
        .typed(theme::TAG)
        .text_color(theme::ACCENT)
        .child(light)
        .child(text.into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Good to know.
    Calm,
    /// Something is wrong, or somebody has to think before going on.
    Problem,
}

/// A message that stays where it is. Whoever places it says how urgent it is with a role.
pub fn notice(text: impl Into<SharedString>, tone: Tone) -> Div {
    notice_with(text.into(), tone)
}

/// The same with something to press below its words, for instance.
pub fn notice_with(content: impl IntoElement, tone: Tone) -> Div {
    let (face, ink) = match tone {
        Tone::Calm => (theme::SOFT, theme::ACCENT),
        Tone::Problem => (theme::RED_BG, theme::RED),
    };
    div()
        .flex()
        .items_start()
        .gap(px(9.))
        .px(px(14.))
        .py(px(11.))
        .rounded(theme::SMALL_RADIUS)
        .bg(face)
        .typed(theme::NOTICE)
        .text_color(ink)
        .child(Icon::Info.view(icon::SMALL, ink).mt(px(1.)))
        .child(div().min_w_0().child(content))
}

/// A line between groups of things that stand next to each other.
pub fn rule(height: Pixels) -> Div {
    div().flex_none().w(px(1.)).h(height).bg(theme::LINE)
}

/// Stands for somebody without a picture.
pub fn avatar(name: &str, size: Pixels) -> Div {
    initial(name, size, size * (14. / 32.))
}

/// The first letter of the name in a circle.
pub fn initial(name: &str, size: Pixels, letter: Pixels) -> Div {
    let first = name.trim().chars().next().map(String::from);
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(size)
        .rounded_full()
        .bg(theme::INITIAL)
        .typed(Type::new(letter.as_f32(), 400., 1.6))
        .text_color(theme::WHITE)
        .children(first)
}

/// Its digits all have the same width, so that nothing moves while it runs.
pub fn running_time(time: impl Into<SharedString>, words: Type) -> Div {
    div()
        .flex_none()
        .typed(words)
        .font(Font {
            features: FontFeatures(Arc::new(vec![("tnum".into(), 1)])),
            ..theme::font(words.weight)
        })
        .child(spaced(time, px(words.size * 0.02)))
}

/// Somebody is speaking: four lines that rise and fall.
pub fn wave(id: impl Into<ElementId>, color: Rgba, cx: &App) -> AnyElement {
    /// Height, and how far ahead of the first line it is, in seconds.
    const LINES: [(f32, f32); 4] = [(6., 0.), (14., 0.5), (9., 0.2), (4., 0.7)];
    const RISE: f32 = 0.85;
    // Up and down again.
    const ROUND: f32 = 2. * RISE;
    let lines = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(2.))
        .h(px(16.));
    let line = move |height: f32| div().w(px(3.)).h(px(height)).rounded(px(1.5)).bg(color);
    if cx.reduce_motion() {
        return lines
            .children(LINES.map(|(height, _)| line(height)))
            .into_any_element();
    }
    let share = |ahead: f32, round: f32| {
        let at = (round * ROUND + ahead) % ROUND / RISE;
        let at = if at > 1. { 2. - at } else { at };
        match at {
            ..0.6 => 0.5 + 0.5 * ease_in_out(at / 0.6),
            _ => 1. - 0.22 * ease_in_out((at - 0.6) / 0.4),
        }
    };
    let round = Animation::new(Duration::from_secs_f32(ROUND)).repeat();
    lines
        .with_animation(id, round.with_max_fps(MOTION_FPS), move |lines, round| {
            lines.children(LINES.map(|(height, ahead)| line(height * share(ahead, round))))
        })
        .into_any_element()
}

/// Enough for small things that move for as long as somebody speaks. Each step draws the whole window.
pub const MOTION_FPS: f32 = 30.;
